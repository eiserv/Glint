//! Direct3D 11 renderer. It draws a [`Scene`] into any render target and knows nothing about
//! windows, so the overlay, the settings preview and the tests share the same code.

pub mod effects;

use glint_core::caret::{RibbonPoint, RIBBON_POINTS};
use glint_core::motion::{Stamp, MAX_STAMPS};
use glint_core::raster::CursorImage;
use std::cell::Cell;
use windows::core::{Interface, Result};
use windows::Win32::Foundation::{HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;

/// Shapes per scene. More are ignored.
pub const MAX_SHAPES: usize = 256;

macro_rules! shader {
    ($name:literal) => {
        include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".cso")).as_slice()
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Adapter {
    /// The GPU of the main display. The pictures of any other one would have to be copied over for
    /// each frame, and this one is awake anyway.
    Display,
    /// The most economical GPU, with the software rasterizer as fallback.
    Economical,
    /// The software rasterizer, which gives identical results on every machine.
    Software,
}

pub struct Gpu {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext1,
}

impl Gpu {
    pub fn new(adapter: Adapter) -> Result<Self> {
        let display = (adapter == Adapter::Display).then(main_adapter).flatten();
        let create = |a: IDXGIAdapter| Self::create(Some(&a), D3D_DRIVER_TYPE_UNKNOWN).ok();
        if let Some(gpu) = display.and_then(create) {
            return Ok(gpu);
        }
        if let Some(gpu) = (adapter != Adapter::Software).then(economical_adapter).flatten().and_then(create)
        {
            return Ok(gpu);
        }
        Self::create(None, D3D_DRIVER_TYPE_WARP)
    }

    /// Whether another GPU drives the main display by now, for example after docking a notebook.
    pub fn is_misplaced(&self) -> bool {
        let id = |adapter: IDXGIAdapter| unsafe { adapter.GetDesc() }.ok().map(|d| d.AdapterLuid);
        let own = unsafe { self.device.cast::<IDXGIDevice>().and_then(|d| d.GetAdapter()) };
        main_adapter().is_some_and(|main| id(main) != own.ok().and_then(id))
    }

    fn create(adapter: Option<&IDXGIAdapter>, kind: D3D_DRIVER_TYPE) -> Result<Self> {
        let (mut device, mut context) = (None, None);
        unsafe {
            D3D11CreateDevice(
                adapter,
                kind,
                HMODULE::default(),
                // Driver threads cost memory and bring nothing for a handful of draw calls.
                D3D11_CREATE_DEVICE_BGRA_SUPPORT
                    | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS,
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
        }
        let context = context.expect("set on success");
        Ok(Self { device: device.expect("set on success"), context: context.cast()? })
    }

    /// Name of the adapter in use.
    pub fn adapter_name(&self) -> String {
        let name = || unsafe {
            let desc = self.device.cast::<IDXGIDevice>()?.GetAdapter()?.GetDesc()?;
            let end = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
            Result::Ok(String::from_utf16_lossy(&desc.Description[..end]))
        };
        name().unwrap_or_default()
    }

    /// Creates a texture that can be drawn to and sampled.
    pub fn target(&self, width: u32, height: u32, format: DXGI_FORMAT) -> Result<Target> {
        let desc = texture_desc(width, height, format, D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE);
        let (mut texture, mut rtv, mut srv) = (None, None, None);
        unsafe {
            self.device.CreateTexture2D(&desc, None, Some(&mut texture))?;
            let texture: ID3D11Texture2D = texture.expect("set on success");
            self.device.CreateRenderTargetView(&texture, None, Some(&mut rtv))?;
            self.device.CreateShaderResourceView(&texture, None, Some(&mut srv))?;
            Ok(Target {
                texture,
                rtv: rtv.expect("set on success"),
                srv: srv.expect("set on success"),
                width,
                height,
            })
        }
    }

    /// Copies a BGRA target back to memory. Meant for tests and tools.
    pub fn read(&self, target: &Target) -> Result<Vec<u8>> {
        let mut desc =
            texture_desc(target.width, target.height, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_FLAG(0));
        desc.Usage = D3D11_USAGE_STAGING;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        let mut staging = None;
        unsafe {
            self.device.CreateTexture2D(&desc, None, Some(&mut staging))?;
            let staging = staging.expect("set on success");
            self.context.CopyResource(&staging, &target.texture);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            let row = target.width as usize * 4;
            let mut pixels = Vec::with_capacity(row * target.height as usize);
            for y in 0..target.height as usize {
                let start = (map.pData as *const u8).add(y * map.RowPitch as usize);
                pixels.extend_from_slice(std::slice::from_raw_parts(start, row));
            }
            self.context.Unmap(&staging, 0);
            Ok(pixels)
        }
    }

    /// Returns memory to the driver while nothing is drawn.
    pub fn trim(&self) {
        unsafe {
            self.context.ClearState();
            self.context.Flush();
            if let Ok(device) = self.device.cast::<IDXGIDevice3>() {
                device.Trim();
            }
        }
    }

    pub fn is_lost(&self) -> bool {
        unsafe { self.device.GetDeviceRemovedReason().is_err() }
    }
}

fn economical_adapter() -> Option<IDXGIAdapter> {
    unsafe {
        let factory: IDXGIFactory6 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).ok()?;
        factory.EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_MINIMUM_POWER).ok()
    }
}

/// The adapter of the main display, which always starts at the origin.
fn main_adapter() -> Option<IDXGIAdapter> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let is_main = |output: IDXGIOutput| {
            output.GetDesc().is_ok_and(|d| {
                let area = d.DesktopCoordinates;
                d.AttachedToDesktop.as_bool() && (area.left, area.top) == (0, 0)
            })
        };
        (0..)
            .map_while(|i| factory.EnumAdapters(i).ok())
            .find(|adapter| (0..).map_while(|i| adapter.EnumOutputs(i).ok()).any(is_main))
    }
}

fn texture_desc(width: u32, height: u32, format: DXGI_FORMAT, bind: D3D11_BIND_FLAG) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind.0 as u32,
        ..Default::default()
    }
}

pub struct Target {
    pub texture: ID3D11Texture2D,
    pub rtv: ID3D11RenderTargetView,
    srv: ID3D11ShaderResourceView,
    pub width: u32,
    pub height: u32,
}

/// A cursor image on the GPU, sharp and diffused.
pub struct Sprite {
    srv: ID3D11ShaderResourceView,
    /// Size including the transparent border.
    pub size: (f32, f32),
    pub hotspot: (f32, f32),
    /// Edge length of a square with the same area as the visible pixels.
    pub visible_width: f32,
}

impl Sprite {
    pub fn new(gpu: &Gpu, cursor: &CursorImage) -> Result<Self> {
        let (w, h) = (cursor.image.width as usize, cursor.image.height as usize);
        let source = cursor.image.premultiplied();
        let coverage: u32 = source.chunks_exact(4).map(|p| p[3] as u32).sum();
        let visible_width = (coverage as f32 / 255.0).sqrt();
        // The transparent border makes room for the diffused version and lets bilinear filtering
        // smooth the outermost edge of the sharp one.
        let sigma = (visible_width * 0.22).clamp(1.0, 14.0);
        let border = (sigma * 2.5).ceil() as usize + 1;
        let (pw, ph) = (w + border * 2, h + border * 2);
        let mut sharp = vec![0u8; pw * ph * 4];
        for y in 0..h {
            let to = ((y + border) * pw + border) * 4;
            sharp[to..to + w * 4].copy_from_slice(&source[y * w * 4..(y + 1) * w * 4]);
        }
        let soft = diffuse(&sharp, pw, ph, sigma);
        let mut desc =
            texture_desc(pw as u32, ph as u32, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_SHADER_RESOURCE);
        desc.Usage = D3D11_USAGE_IMMUTABLE;
        desc.ArraySize = 2;
        let data = [&sharp, &soft].map(|pixels| D3D11_SUBRESOURCE_DATA {
            pSysMem: pixels.as_ptr() as *const _,
            SysMemPitch: pw as u32 * 4,
            SysMemSlicePitch: 0,
        });
        let (mut texture, mut srv) = (None, None);
        unsafe {
            gpu.device.CreateTexture2D(&desc, Some(data.as_ptr()), Some(&mut texture))?;
            let texture: ID3D11Texture2D = texture.expect("set on success");
            gpu.device.CreateShaderResourceView(&texture, None, Some(&mut srv))?;
        }
        Ok(Self {
            srv: srv.expect("set on success"),
            size: (pw as f32, ph as f32),
            hotspot: (
                (cursor.hotspot.0 as usize + border) as f32,
                (cursor.hotspot.1 as usize + border) as f32,
            ),
            visible_width,
        })
    }
}

/// Gaussian blur of premultiplied pixels.
fn diffuse(pixels: &[u8], w: usize, h: usize, sigma: f32) -> Vec<u8> {
    let reach = (sigma * 2.5).ceil() as isize;
    let mut kernel: Vec<f32> =
        (-reach..=reach).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
    let total: f32 = kernel.iter().sum();
    kernel.iter_mut().for_each(|k| *k /= total);
    let mut current: Vec<f32> = pixels.iter().map(|&p| p as f32).collect();
    for (dx, dy) in [(1isize, 0isize), (0, 1)] {
        let mut next = vec![0.0f32; current.len()];
        for y in 0..h as isize {
            for x in 0..w as isize {
                for (i, k) in (-reach..=reach).zip(&kernel) {
                    let (sx, sy) = (x + i * dx, y + i * dy);
                    if (0..w as isize).contains(&sx) && (0..h as isize).contains(&sy) {
                        let (to, from) =
                            ((y as usize * w + x as usize) * 4, (sy as usize * w + sx as usize) * 4);
                        for c in 0..4 {
                            next[to + c] += current[from + c] * k;
                        }
                    }
                }
            }
        }
        current = next;
    }
    current.iter().map(|v| (v + 0.5) as u8).collect()
}

/// A shape instance. The layout is shared with the vertex shader.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Shape {
    center: (f32, f32),
    kind: f32,
    radius: f32,
    thickness: f32,
    color: [f32; 4],
}

impl Shape {
    pub fn ring(center: (f32, f32), radius: f32, thickness: f32, color: [f32; 4]) -> Self {
        Self { center, kind: 0.0, radius, thickness, color }
    }

    pub fn glow(center: (f32, f32), radius: f32, color: [f32; 4]) -> Self {
        Self { center, kind: 1.0, radius, thickness: 0.0, color }
    }

    pub fn spark(center: (f32, f32), radius: f32, color: [f32; 4]) -> Self {
        Self { center, kind: 2.0, radius, thickness: 0.0, color }
    }
}

/// The smear of the text caret. The layout is shared with the pixel shader.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Ribbon {
    points: [RibbonPoint; RIBBON_POINTS],
    color: [f32; 4],
    softness: f32,
    length: f32,
    forward: (f32, f32),
}

impl Ribbon {
    /// Returns `None` unless there is a complete set of points.
    pub fn new(points: &[RibbonPoint], color: [f32; 4], softness: f32) -> Option<Self> {
        let points: [RibbonPoint; RIBBON_POINTS] = points.try_into().ok()?;
        let head = points[0];
        let away = |p: &RibbonPoint| (p.x - head.x).hypot(p.y - head.y);
        let length = points.windows(2).map(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y)).sum();
        // The very first points can swing past the caret, so the direction comes from further back.
        let far = points.iter().max_by(|a, b| away(a).total_cmp(&away(b)))?;
        let behind = points.iter().find(|p| away(p) > head.radius * 1.2).unwrap_or(far);
        let distance = away(behind).max(1e-3);
        let forward = ((head.x - behind.x) / distance, (head.y - behind.y) / distance);
        Some(Self { points, color, softness, length, forward })
    }
}

/// World space rectangle in whole pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Region {
    const EMPTY: Self = Self { left: i32::MAX, top: i32::MAX, right: i32::MIN, bottom: i32::MIN };

    pub fn width(&self) -> u32 {
        (self.right - self.left).max(0) as u32
    }

    pub fn height(&self) -> u32 {
        (self.bottom - self.top).max(0) as u32
    }

    pub fn is_empty(&self) -> bool {
        self.left >= self.right || self.top >= self.bottom
    }

    fn include(&mut self, x: f32, y: f32) {
        self.left = self.left.min(x.floor() as i32);
        self.top = self.top.min(y.floor() as i32);
        self.right = self.right.max(x.ceil() as i32);
        self.bottom = self.bottom.max(y.ceil() as i32);
    }

    pub fn intersect(self, o: Region) -> Region {
        Region {
            left: self.left.max(o.left),
            top: self.top.max(o.top),
            right: self.right.min(o.right),
            bottom: self.bottom.min(o.bottom),
        }
    }
}

/// Everything visible in one frame, in world coordinates.
#[derive(Default)]
pub struct Scene<'a> {
    pub sprite: Option<&'a Sprite>,
    pub stamps: &'a [Stamp],
    /// Opacity of the stamps.
    pub opacity: f32,
    /// Replaces the cursor colors by the given amount.
    pub tint: [f32; 4],
    /// The color at the end of the trail.
    pub tint_end: [f32; 3],
    /// Samples the cursor without filtering.
    pub nearest: bool,
    /// Drawn below the blur.
    pub under: &'a [Shape],
    /// A single opaque cursor above the blur.
    pub cursor: Option<(&'a Sprite, Stamp)>,
    /// Drawn above everything.
    pub over: &'a [Shape],
    pub ribbon: Option<&'a Ribbon>,
}

impl Scene<'_> {
    pub fn bounds(&self) -> Region {
        let mut region = Region::EMPTY;
        let mut sprite = |s: &Sprite, stamp: &Stamp| {
            let center = (stamp.x - s.hotspot.0 + s.size.0 / 2.0, stamp.y - s.hotspot.1 + s.size.1 / 2.0);
            let half = (s.size.0 / 2.0 * stamp.scale, s.size.1 / 2.0 * stamp.scale);
            region.include(center.0 - half.0, center.1 - half.1);
            region.include(center.0 + half.0, center.1 + half.1);
        };
        if let Some(s) = self.sprite {
            self.stamps.iter().for_each(|stamp| sprite(s, stamp));
        }
        if let Some((s, stamp)) = &self.cursor {
            sprite(s, stamp);
        }
        for shape in self.under.iter().chain(self.over) {
            let margin = shape.radius + shape.thickness + 2.0;
            region.include(shape.center.0 - margin, shape.center.1 - margin);
            region.include(shape.center.0 + margin, shape.center.1 + margin);
        }
        if let Some(ribbon) = self.ribbon {
            for p in &ribbon.points {
                let margin = p.radius + ribbon.softness + 2.0;
                region.include(p.x - margin, p.y - margin);
                region.include(p.x + margin, p.y + margin);
            }
        }
        region
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
struct Constants {
    origin: [f32; 2],
    region: [f32; 2],
    sprite_size: [f32; 2],
    hotspot: [f32; 2],
    tint: [f32; 4],
    opacity: f32,
    unused: f32,
    offset: [f32; 2],
    tint_end: [f32; 4],
}

pub struct Renderer {
    stamp_vs: ID3D11VertexShader,
    stamp_ps: ID3D11PixelShader,
    stamp_layout: ID3D11InputLayout,
    shape_vs: ID3D11VertexShader,
    shape_ps: ID3D11PixelShader,
    shape_layout: ID3D11InputLayout,
    resolve_vs: ID3D11VertexShader,
    resolve_ps: ID3D11PixelShader,
    ribbon_ps: ID3D11PixelShader,
    constants: ID3D11Buffer,
    stamps: ID3D11Buffer,
    shapes: ID3D11Buffer,
    ribbon: ID3D11Buffer,
    smooth: ID3D11SamplerState,
    nearest: ID3D11SamplerState,
    add: ID3D11BlendState,
    over: ID3D11BlendState,
    rasterizer: ID3D11RasterizerState,
    accumulation: Option<Target>,
    /// What the buffer of the constants holds. Several passes share the same values.
    uploaded: Cell<Constants>,
}

impl Renderer {
    pub fn new(gpu: &Gpu) -> Result<Self> {
        let d = &gpu.device;
        let sized = |name: windows::core::PCSTR, offset: u32, format: DXGI_FORMAT| D3D11_INPUT_ELEMENT_DESC {
            SemanticName: name,
            SemanticIndex: 0,
            Format: format,
            InputSlot: 0,
            AlignedByteOffset: offset,
            InputSlotClass: D3D11_INPUT_PER_INSTANCE_DATA,
            InstanceDataStepRate: 1,
        };
        let element = |name, offset| sized(name, offset, DXGI_FORMAT_R32G32B32A32_FLOAT);
        use windows::core::s;
        unsafe {
            let vertex = |code: &[u8]| {
                let mut shader = None;
                d.CreateVertexShader(code, None, Some(&mut shader)).map(|_| shader.expect("set on success"))
            };
            let pixel = |code: &[u8]| {
                let mut shader = None;
                d.CreatePixelShader(code, None, Some(&mut shader)).map(|_| shader.expect("set on success"))
            };
            let layout = |elements: &[D3D11_INPUT_ELEMENT_DESC], code: &[u8]| {
                let mut layout = None;
                d.CreateInputLayout(elements, code, Some(&mut layout))
                    .map(|_| layout.expect("set on success"))
            };
            let buffer = |size: usize, bind: D3D11_BIND_FLAG| {
                let desc = D3D11_BUFFER_DESC {
                    ByteWidth: size as u32,
                    Usage: D3D11_USAGE_DYNAMIC,
                    BindFlags: bind.0 as u32,
                    CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                    ..Default::default()
                };
                let mut buffer = None;
                d.CreateBuffer(&desc, None, Some(&mut buffer)).map(|_| buffer.expect("set on success"))
            };
            let sampler = |filter: D3D11_FILTER| {
                let desc = D3D11_SAMPLER_DESC {
                    Filter: filter,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    MaxLOD: f32::MAX,
                    ..Default::default()
                };
                let mut sampler = None;
                d.CreateSamplerState(&desc, Some(&mut sampler)).map(|_| sampler.expect("set on success"))
            };
            let blend = |destination: D3D11_BLEND| {
                let mut desc = D3D11_BLEND_DESC::default();
                desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                    BlendEnable: true.into(),
                    SrcBlend: D3D11_BLEND_ONE,
                    DestBlend: destination,
                    BlendOp: D3D11_BLEND_OP_ADD,
                    SrcBlendAlpha: D3D11_BLEND_ONE,
                    DestBlendAlpha: destination,
                    BlendOpAlpha: D3D11_BLEND_OP_ADD,
                    RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
                };
                let mut state = None;
                d.CreateBlendState(&desc, Some(&mut state)).map(|_| state.expect("set on success"))
            };
            let mut rasterizer = None;
            d.CreateRasterizerState(
                &D3D11_RASTERIZER_DESC {
                    FillMode: D3D11_FILL_SOLID,
                    CullMode: D3D11_CULL_NONE,
                    DepthClipEnable: true.into(),
                    ..Default::default()
                },
                Some(&mut rasterizer),
            )?;
            Ok(Self {
                stamp_vs: vertex(shader!("stamp_vs"))?,
                stamp_ps: pixel(shader!("stamp_ps"))?,
                stamp_layout: layout(
                    &[element(s!("STAMP"), 0), sized(s!("SOFT"), 16, DXGI_FORMAT_R32G32_FLOAT)],
                    shader!("stamp_vs"),
                )?,
                shape_vs: vertex(shader!("shape_vs"))?,
                shape_ps: pixel(shader!("shape_ps"))?,
                shape_layout: layout(
                    &[
                        sized(s!("CENTER"), 0, DXGI_FORMAT_R32G32_FLOAT),
                        sized(s!("PARAMS"), 8, DXGI_FORMAT_R32G32B32_FLOAT),
                        element(s!("COLOR"), 20),
                    ],
                    shader!("shape_vs"),
                )?,
                resolve_vs: vertex(shader!("resolve_vs"))?,
                resolve_ps: pixel(shader!("resolve_ps"))?,
                ribbon_ps: pixel(shader!("ribbon_ps"))?,
                constants: buffer(size_of::<Constants>(), D3D11_BIND_CONSTANT_BUFFER)?,
                stamps: buffer(MAX_STAMPS * size_of::<Stamp>(), D3D11_BIND_VERTEX_BUFFER)?,
                shapes: buffer(MAX_SHAPES * size_of::<Shape>(), D3D11_BIND_VERTEX_BUFFER)?,
                ribbon: buffer(size_of::<Ribbon>(), D3D11_BIND_CONSTANT_BUFFER)?,
                smooth: sampler(D3D11_FILTER_MIN_MAG_MIP_LINEAR)?,
                nearest: sampler(D3D11_FILTER_MIN_MAG_MIP_POINT)?,
                add: blend(D3D11_BLEND_ONE)?,
                over: blend(D3D11_BLEND_INV_SRC_ALPHA)?,
                rasterizer: rasterizer.expect("set on success"),
                accumulation: None,
                uploaded: Cell::default(),
            })
        }
    }

    /// Frees the intermediate target, which is recreated on demand.
    pub fn release_targets(&mut self) {
        self.accumulation = None;
    }

    /// Draws `region` of a scene to `offset` inside of a target. `size` is the area that belongs to
    /// this scene. It is cleared before, and may be larger than the region.
    pub fn render(
        &mut self,
        gpu: &Gpu,
        target: &ID3D11RenderTargetView,
        offset: (i32, i32),
        size: (u32, u32),
        region: Region,
        scene: &Scene,
    ) -> Result<()> {
        let c = &gpu.context;
        let (width, height) = (region.width(), region.height());
        let mut constants = Constants {
            origin: [region.left as f32, region.top as f32],
            region: [width as f32, height as f32],
            tint: scene.tint,
            opacity: scene.opacity,
            offset: [offset.0 as f32, offset.1 as f32],
            tint_end: [scene.tint_end[0], scene.tint_end[1], scene.tint_end[2], 0.0],
            ..Default::default()
        };
        let area = RECT {
            left: offset.0,
            top: offset.1,
            right: offset.0 + size.0 as i32,
            bottom: offset.1 + size.1 as i32,
        };
        let has_blur = scene.sprite.is_some() && !scene.stamps.is_empty();
        unsafe {
            c.RSSetState(&self.rasterizer);
            c.PSSetConstantBuffers(0, Some(&[Some(self.constants.clone())]));
            c.VSSetConstantBuffers(0, Some(&[Some(self.constants.clone())]));
            c.PSSetSamplers(
                0,
                Some(&[Some(if scene.nearest { &self.nearest } else { &self.smooth }.clone())]),
            );

            if has_blur {
                self.ensure_accumulation(gpu, width, height)?;
                let accumulation = self.accumulation.as_ref().expect("created above");
                c.PSSetShaderResources(0, Some(&[None]));
                c.OMSetRenderTargets(Some(&[Some(accumulation.rtv.clone())]), None);
                let full = RECT { left: 0, top: 0, right: width as i32, bottom: height as i32 };
                c.ClearView(&accumulation.rtv, &[0.0; 4], Some(&[full]));
                c.OMSetBlendState(&self.add, None, u32::MAX);
                viewport(c, (0, 0), width, height);
                if let Some(sprite) = scene.sprite {
                    self.draw_stamps(c, sprite, scene.stamps, &mut constants)?;
                }
            }

            c.OMSetRenderTargets(Some(&[Some(target.clone())]), None);
            c.ClearView(target, &[0.0; 4], Some(&[area]));
            c.OMSetBlendState(&self.over, None, u32::MAX);
            viewport(c, offset, width, height);
            self.draw_shapes(c, scene.under, &constants)?;
            if has_blur {
                let accumulation = self.accumulation.as_ref().expect("created above");
                self.set_constants(c, &constants)?;
                c.IASetInputLayout(None);
                c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                c.VSSetShader(&self.resolve_vs, None);
                c.PSSetShader(&self.resolve_ps, None);
                c.PSSetShaderResources(0, Some(&[Some(accumulation.srv.clone())]));
                c.Draw(3, 0);
            }
            if let Some(ribbon) = scene.ribbon {
                self.set_constants(c, &constants)?;
                upload(c, &self.ribbon, std::slice::from_ref(ribbon))?;
                c.PSSetConstantBuffers(1, Some(&[Some(self.ribbon.clone())]));
                c.IASetInputLayout(None);
                c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                c.VSSetShader(&self.resolve_vs, None);
                c.PSSetShader(&self.ribbon_ps, None);
                c.Draw(3, 0);
            }
            if let Some((sprite, stamp)) = &scene.cursor {
                constants.tint = [0.0; 4];
                self.draw_stamps(c, sprite, std::slice::from_ref(stamp), &mut constants)?;
            }
            self.draw_shapes(c, scene.over, &constants)?;
            // The next frame binds the accumulation texture as a target again.
            c.PSSetShaderResources(0, Some(&[None]));
            c.OMSetRenderTargets(None, None);
        }
        Ok(())
    }

    fn ensure_accumulation(&mut self, gpu: &Gpu, width: u32, height: u32) -> Result<()> {
        let fits = self.accumulation.as_ref().is_some_and(|t| t.width >= width && t.height >= height);
        if !fits {
            let old = self.accumulation.take().map_or((0, 0), |t| (t.width, t.height));
            let grow = |needed: u32, old: u32| needed.max(old).next_multiple_of(128);
            let (w, h) = (grow(width, old.0), grow(height, old.1));
            self.accumulation = Some(gpu.target(w, h, DXGI_FORMAT_R16G16B16A16_FLOAT)?);
        }
        Ok(())
    }

    unsafe fn set_constants(&self, c: &ID3D11DeviceContext1, constants: &Constants) -> Result<()> {
        if self.uploaded.get() != *constants {
            upload(c, &self.constants, std::slice::from_ref(constants))?;
            self.uploaded.set(*constants);
        }
        Ok(())
    }

    unsafe fn draw_stamps(
        &self,
        c: &ID3D11DeviceContext1,
        sprite: &Sprite,
        stamps: &[Stamp],
        constants: &mut Constants,
    ) -> Result<()> {
        if stamps.is_empty() {
            return Ok(());
        }
        let stamps = &stamps[..stamps.len().min(MAX_STAMPS)];
        constants.sprite_size = [sprite.size.0, sprite.size.1];
        constants.hotspot = [sprite.hotspot.0, sprite.hotspot.1];
        self.set_constants(c, constants)?;
        upload(c, &self.stamps, stamps)?;
        c.VSSetShader(&self.stamp_vs, None);
        c.PSSetShader(&self.stamp_ps, None);
        c.PSSetShaderResources(1, Some(&[Some(sprite.srv.clone())]));
        instances(c, &self.stamp_layout, &self.stamps, size_of::<Stamp>());
        c.DrawInstanced(4, stamps.len() as u32, 0, 0);
        Ok(())
    }

    unsafe fn draw_shapes(
        &self,
        c: &ID3D11DeviceContext1,
        shapes: &[Shape],
        constants: &Constants,
    ) -> Result<()> {
        if shapes.is_empty() {
            return Ok(());
        }
        let shapes = &shapes[..shapes.len().min(MAX_SHAPES)];
        self.set_constants(c, constants)?;
        upload(c, &self.shapes, shapes)?;
        c.VSSetShader(&self.shape_vs, None);
        c.PSSetShader(&self.shape_ps, None);
        instances(c, &self.shape_layout, &self.shapes, size_of::<Shape>());
        c.DrawInstanced(4, shapes.len() as u32, 0, 0);
        Ok(())
    }
}

unsafe fn instances(
    c: &ID3D11DeviceContext1,
    layout: &ID3D11InputLayout,
    buffer: &ID3D11Buffer,
    stride: usize,
) {
    c.IASetInputLayout(layout);
    c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
    c.IASetVertexBuffers(0, 1, Some(&Some(buffer.clone())), Some(&(stride as u32)), Some(&0));
}

unsafe fn viewport(c: &ID3D11DeviceContext1, offset: (i32, i32), width: u32, height: u32) {
    c.RSSetViewports(Some(&[D3D11_VIEWPORT {
        TopLeftX: offset.0 as f32,
        TopLeftY: offset.1 as f32,
        Width: width as f32,
        Height: height as f32,
        MinDepth: 0.0,
        MaxDepth: 1.0,
    }]));
}

unsafe fn upload<T: Copy>(c: &ID3D11DeviceContext1, buffer: &ID3D11Buffer, data: &[T]) -> Result<()> {
    let mut map = D3D11_MAPPED_SUBRESOURCE::default();
    c.Map(buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut map))?;
    std::ptr::copy_nonoverlapping(data.as_ptr(), map.pData as *mut T, data.len());
    c.Unmap(buffer, 0);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use glint_core::config::{BlurStyle, Motion};
    use glint_core::designs::DESIGNS;
    use glint_core::motion::{Trail, TrailParams};
    use glint_core::CursorRole;

    const SIZE: u32 = 512;

    fn draw(gpu: &Gpu, scene: &Scene, offset: (i32, i32), region: Region) -> Vec<u8> {
        let target = gpu.target(SIZE, SIZE, DXGI_FORMAT_B8G8R8A8_UNORM).unwrap();
        let size = (region.width(), region.height());
        Renderer::new(gpu).unwrap().render(gpu, &target.rtv, offset, size, region, scene).unwrap();
        gpu.read(&target).unwrap()
    }

    fn alpha(pixels: &[u8], x: u32, y: u32) -> u8 {
        pixels[((y * SIZE + x) * 4 + 3) as usize]
    }

    #[test]
    fn blur_is_continuous_and_stays_behind_the_pointer() {
        let gpu = Gpu::new(Adapter::Software).unwrap();
        let cursor = DESIGNS[0].render(CursorRole::Arrow, 32, [0; 3], 0);
        let sprite = Sprite::new(&gpu, &cursor).unwrap();
        let motion = Motion { prediction: 0.0, style: BlurStyle::Shutter, ..Default::default() };
        let frame = 1.0 / 144.0;
        let mut trail = Trail::default();
        // 3600 pixels per second, 25 pixels between frames.
        for i in 0..12 {
            trail.push(100.0 + i as f32 * 25.0, 200.0, i as f64 * frame, frame);
        }
        let mut stamps = Vec::new();
        let params = TrailParams::new(&motion, 1.0, 1.0, sprite.visible_width);
        trail.stamps(11.0 * frame, frame, &params, &mut stamps);
        let scene = Scene { sprite: Some(&sprite), stamps: &stamps, opacity: 0.6, ..Default::default() };
        let bounds = scene.bounds();
        assert!(bounds.right <= 420 && bounds.left >= 0, "{bounds:?}");

        let full = Region { left: 0, top: 0, right: SIZE as i32, bottom: SIZE as i32 };
        let pixels = draw(&gpu, &scene, (0, 0), full);
        // Gaps between frames would show up as steps along a row through the cursor body.
        let row: Vec<_> = (200..=375).map(|x| alpha(&pixels, x, 210) as i32).collect();
        assert!(row.iter().rev().take(60).all(|&a| a > 40), "{row:?}");
        assert!(row.windows(2).all(|w| (w[0] - w[1]).abs() <= 8), "{row:?}");
        assert!(row[170] > row[40], "the tail fades out");
        assert!((0..SIZE).all(|y| alpha(&pixels, 420, y) == 0), "nothing is drawn ahead");
        assert!(pixels.iter().skip(3).step_by(4).all(|&a| a <= 155), "opacity is respected");
        assert!(pixels.chunks_exact(4).all(|p| p[0].max(p[1]).max(p[2]) <= p[3]), "premultiplied");

        // The compositor hands out regions of a larger texture, which must not change the result.
        let moved = draw(&gpu, &scene, (37, 11), bounds);
        for (x, y) in [(300, 210), (340, 205), (375, 204)] {
            let (tx, ty) = (x as i32 - bounds.left + 37, y as i32 - bounds.top + 11);
            let (a, b) = (alpha(&pixels, x, y), alpha(&moved, tx as u32, ty as u32));
            assert!(a.abs_diff(b) <= 2, "{a} vs {b} at {x},{y}");
        }
    }

    #[test]
    fn shapes_cover_what_they_describe() {
        let gpu = Gpu::new(Adapter::Software).unwrap();
        let full = Region { left: 0, top: 0, right: SIZE as i32, bottom: SIZE as i32 };
        let white = [1.0; 4];
        // A band from its head at 90 to its tip at 50.
        let points: Vec<_> = (0..RIBBON_POINTS)
            .map(|i| i as f32 / (RIBBON_POINTS - 1) as f32)
            .map(|u| RibbonPoint { x: 90.0 - 40.0 * u, y: 60.0, radius: 10.0 * (1.0 - u) + 0.3, u })
            .collect();
        let ribbon = Ribbon::new(&points, white, 0.0).unwrap();
        let ring = [Shape::ring((200.0, 200.0), 30.0, 4.0, white)];
        let scene = Scene { ribbon: Some(&ribbon), over: &ring, ..Default::default() };
        let pixels = draw(&gpu, &scene, (0, 0), full);
        assert!(alpha(&pixels, 88, 60) > 230 && alpha(&pixels, 88, 52) > 180, "full height at the caret");
        assert_eq!(alpha(&pixels, 93, 60), 0, "nothing ahead of the caret");
        assert!(alpha(&pixels, 60, 60) < 90 && alpha(&pixels, 60, 52) == 0, "thin and faint at the tip");
        assert!(alpha(&pixels, 230, 200) >= 250);
        assert_eq!(alpha(&pixels, 200, 200), 0);
    }
}
