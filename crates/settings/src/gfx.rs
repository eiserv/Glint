//! Thin layer over Direct2D and DirectWrite. All coordinates are device independent pixels.

use crate::theme::{rgba, Color};
use glint_core::raster::Image;
use glint_render::{Adapter, Gpu, Target};
use std::collections::HashMap;
use windows::core::{w, Interface, Result, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows_numerics::Vector2;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn contains(&self, p: (f32, f32)) -> bool {
        p.0 >= self.x && p.0 < self.right() && p.1 >= self.y && p.1 < self.bottom()
    }

    pub fn inset(&self, by: f32) -> Self {
        Self::new(self.x + by, self.y + by, self.w - by * 2.0, self.h - by * 2.0)
    }

    /// A box of the given size at the right edge, vertically centered.
    pub fn right_box(&self, w: f32, h: f32) -> Self {
        Self::new(self.right() - w, self.y + (self.h - h) / 2.0, w, h)
    }

    fn d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x, top: self.y, right: self.right(), bottom: self.bottom() }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Font {
    Body,
    Strong,
    Small,
    Title,
    Icon,
    SmallIcon,
    Mono,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Align {
    Left,
    Center,
    Right,
}

pub struct Gfx {
    pub gpu: Gpu,
    swapchain: IDXGISwapChain1,
    context: ID2D1DeviceContext,
    brush: ID2D1SolidColorBrush,
    write: IDWriteFactory,
    formats: HashMap<(Font, Align), IDWriteTextFormat>,
    pub scale: f32,
}

pub type Bitmap = ID2D1Bitmap1;

impl Gfx {
    pub fn new(window: HWND, scale: f32) -> Result<Self> {
        unsafe {
            let gpu = Gpu::new(Adapter::Economical)?;
            let dxgi: IDXGIDevice = gpu.device.cast()?;
            let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_NONE,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                ..Default::default()
            };
            let swapchain = factory.CreateSwapChainForHwnd(&gpu.device, window, &desc, None, None)?;
            let _ = factory.MakeWindowAssociation(window, DXGI_MWA_NO_ALT_ENTER);
            let d2d: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let context = d2d.CreateDevice(&dxgi)?.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            context.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = context.CreateSolidColorBrush(&rgba(0, 1.0), None)?;
            let write = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut gfx = Self { gpu, swapchain, context, brush, write, formats: HashMap::new(), scale };
            gfx.bind()?;
            Ok(gfx)
        }
    }

    unsafe fn bind(&mut self) -> Result<()> {
        let surface: IDXGISurface = self.swapchain.GetBuffer(0)?;
        let properties = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_IGNORE,
            },
            dpiX: 96.0 * self.scale,
            dpiY: 96.0 * self.scale,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            ..Default::default()
        };
        let bitmap = self.context.CreateBitmapFromDxgiSurface(&surface, Some(&properties))?;
        self.context.SetTarget(&bitmap);
        self.context.SetDpi(96.0 * self.scale, 96.0 * self.scale);
        Ok(())
    }

    pub fn resize(&mut self, scale: f32) -> Result<()> {
        self.scale = scale;
        unsafe {
            self.context.SetTarget(None);
            self.gpu.context.ClearState();
            self.swapchain.ResizeBuffers(0, 0, 0, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
            self.bind()
        }
    }

    pub fn begin(&self, background: Color) {
        unsafe {
            self.context.BeginDraw();
            self.context.Clear(Some(&background));
        }
    }

    pub fn end(&self) -> Result<()> {
        unsafe {
            self.context.EndDraw(None, None)?;
            self.swapchain.Present(1, DXGI_PRESENT(0)).ok()
        }
    }

    fn brush(&self, color: Color) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&color) };
        &self.brush
    }

    pub fn fill(&self, r: Rect, radius: f32, color: Color) {
        let rounded = D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius };
        unsafe { self.context.FillRoundedRectangle(&rounded, self.brush(color)) };
    }

    pub fn stroke(&self, r: Rect, radius: f32, width: f32, color: Color) {
        // Strokes are centered on the edge, moving it inwards keeps them within the rectangle.
        let r = r.inset(width / 2.0);
        let rounded = D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius };
        unsafe { self.context.DrawRoundedRectangle(&rounded, self.brush(color), width, None) };
    }

    pub fn circle(&self, center: (f32, f32), radius: f32, color: Color) {
        let ellipse =
            D2D1_ELLIPSE { point: Vector2 { X: center.0, Y: center.1 }, radiusX: radius, radiusY: radius };
        unsafe { self.context.FillEllipse(&ellipse, self.brush(color)) };
    }

    pub fn ring(&self, center: (f32, f32), radius: f32, width: f32, color: Color) {
        let ellipse =
            D2D1_ELLIPSE { point: Vector2 { X: center.0, Y: center.1 }, radiusX: radius, radiusY: radius };
        unsafe { self.context.DrawEllipse(&ellipse, self.brush(color), width, None) };
    }

    /// Fills a rectangle with a linear gradient, horizontal or vertical.
    pub fn gradient(&self, r: Rect, stops: &[Color], vertical: bool) -> Result<()> {
        let stops: Vec<_> = stops
            .iter()
            .enumerate()
            .map(|(i, c)| D2D1_GRADIENT_STOP { position: i as f32 / (stops.len() - 1) as f32, color: *c })
            .collect();
        let end = if vertical { (r.x, r.bottom()) } else { (r.right(), r.y) };
        let line = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: Vector2 { X: r.x, Y: r.y },
            endPoint: Vector2 { X: end.0, Y: end.1 },
        };
        unsafe {
            let target: &ID2D1RenderTarget = &self.context;
            let stops =
                target.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
            let brush = target.CreateLinearGradientBrush(&line, None, &stops)?;
            self.context.FillRectangle(&r.d2d(), &brush);
        }
        Ok(())
    }

    pub fn push_clip(&self, r: Rect) {
        unsafe { self.context.PushAxisAlignedClip(&r.d2d(), D2D1_ANTIALIAS_MODE_ALIASED) };
    }

    pub fn pop_clip(&self) {
        unsafe { self.context.PopAxisAlignedClip() };
    }

    fn format(&mut self, font: Font, align: Align) -> Result<IDWriteTextFormat> {
        if let Some(format) = self.formats.get(&(font, align)) {
            return Ok(format.clone());
        }
        let (families, size, weight): (&[PCWSTR], f32, DWRITE_FONT_WEIGHT) = match font {
            Font::Body => (&[w!("Segoe UI Variable Text"), w!("Segoe UI")], 14.0, DWRITE_FONT_WEIGHT_NORMAL),
            Font::Strong => {
                (&[w!("Segoe UI Variable Text"), w!("Segoe UI")], 14.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)
            }
            Font::Small => {
                (&[w!("Segoe UI Variable Small"), w!("Segoe UI")], 12.0, DWRITE_FONT_WEIGHT_NORMAL)
            }
            Font::Title => {
                (&[w!("Segoe UI Variable Display"), w!("Segoe UI")], 26.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)
            }
            Font::Icon => {
                (&[w!("Segoe Fluent Icons"), w!("Segoe MDL2 Assets")], 16.0, DWRITE_FONT_WEIGHT_NORMAL)
            }
            Font::SmallIcon => {
                (&[w!("Segoe Fluent Icons"), w!("Segoe MDL2 Assets")], 11.0, DWRITE_FONT_WEIGHT_NORMAL)
            }
            Font::Mono => (&[w!("Cascadia Mono"), w!("Consolas")], 15.0, DWRITE_FONT_WEIGHT_NORMAL),
        };
        unsafe {
            let mut collection = None;
            self.write.GetSystemFontCollection(&mut collection, false)?;
            let installed = |family: &PCWSTR| {
                let (mut index, mut exists) = (0, Default::default());
                collection.as_ref().is_some_and(|c| {
                    c.FindFamilyName(*family, &mut index, &mut exists).is_ok() && exists.as_bool()
                })
            };
            let family = families.iter().find(|f| installed(f)).unwrap_or(&families[families.len() - 1]);
            let format = self.write.CreateTextFormat(
                *family,
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("en-us"),
            )?;
            format.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            self.formats.insert((font, align), format.clone());
            Ok(format)
        }
    }

    fn layout(
        &mut self,
        text: &str,
        font: Font,
        align: Align,
        w: f32,
        h: f32,
        wrap: bool,
    ) -> Result<IDWriteTextLayout> {
        let format = self.format(font, align)?;
        let text: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let layout = self.write.CreateTextLayout(&text, &format, w.max(0.0), h.max(0.0))?;
            if !wrap {
                layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                let sign = self.write.CreateEllipsisTrimmingSign(&format)?;
                let trimming = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..Default::default()
                };
                layout.SetTrimming(&trimming, &sign)?;
            }
            Ok(layout)
        }
    }

    /// Draws a single line that ends with an ellipsis where it does not fit.
    pub fn text(&mut self, text: &str, r: Rect, font: Font, align: Align, color: Color) {
        self.draw_text(text, r, font, align, color, false);
    }

    /// Draws text with line breaks.
    pub fn paragraph(&mut self, text: &str, r: Rect, font: Font, color: Color) {
        self.draw_text(text, r, font, Align::Left, color, true);
    }

    fn draw_text(&mut self, text: &str, r: Rect, font: Font, align: Align, color: Color, wrap: bool) {
        if let Ok(layout) = self.layout(text, font, align, r.w, r.h, wrap) {
            let origin = Vector2 { X: r.x, Y: r.y };
            let options = D2D1_DRAW_TEXT_OPTIONS_NONE;
            unsafe { self.context.DrawTextLayout(origin, &layout, self.brush(color), options) };
        }
    }

    /// Width and height of a text that may use up to `width`.
    pub fn measure(&mut self, text: &str, font: Font, width: f32) -> (f32, f32) {
        let mut metrics = DWRITE_TEXT_METRICS::default();
        if let Ok(layout) = self.layout(text, font, Align::Left, width, 10_000.0, true) {
            let _ = unsafe { layout.GetMetrics(&mut metrics) };
        }
        (metrics.widthIncludingTrailingWhitespace.ceil(), metrics.height.ceil())
    }

    /// Uploads an image. One image pixel covers one physical pixel.
    pub fn bitmap(&self, image: &Image) -> Result<Bitmap> {
        let properties = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: premultiplied(),
            dpiX: 96.0 * self.scale,
            dpiY: 96.0 * self.scale,
            ..Default::default()
        };
        let pixels = image.premultiplied();
        let size = D2D_SIZE_U { width: image.width, height: image.height };
        unsafe {
            self.context.CreateBitmap(size, Some(pixels.as_ptr() as *const _), image.width * 4, &properties)
        }
    }

    /// Makes a render target of the shared renderer usable as a bitmap.
    pub fn wrap(&self, target: &Target) -> Result<Bitmap> {
        let properties = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: premultiplied(),
            dpiX: 96.0 * self.scale,
            dpiY: 96.0 * self.scale,
            ..Default::default()
        };
        unsafe {
            self.context
                .CreateBitmapFromDxgiSurface(&target.texture.cast::<IDXGISurface>()?, Some(&properties))
        }
    }

    pub fn draw(&self, bitmap: &Bitmap, r: Rect) {
        unsafe {
            let target: &ID2D1RenderTarget = &self.context;
            target.DrawBitmap(bitmap, Some(&r.d2d()), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
        }
    }

    /// Submits pending drawing, so the shared device can be used by the other renderer.
    pub fn flush(&self) {
        let _ = unsafe { self.context.Flush(None, None) };
    }

    /// Rounds to whole physical pixels.
    pub fn snap(&self, v: f32) -> f32 {
        (v * self.scale).round() / self.scale
    }
}

fn premultiplied() -> D2D1_PIXEL_FORMAT {
    D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }
}
