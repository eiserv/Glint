//! The click-through window that covers all displays.
//!
//! It has no bitmap of its own. Each layer is a DirectComposition surface just large enough for its
//! content, and position and pixels change in the same commit, so they can never disagree.

use crate::environment::virtual_screen;
use glint_render::{Adapter, Gpu, Region, Renderer, Scene};
use windows::core::{w, Interface, Result};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct3D11::{ID3D11RenderTargetView, ID3D11Texture2D};
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::UI::WindowsAndMessaging::*;

struct Surface {
    surface: IDCompositionSurface,
    width: u32,
    height: u32,
}

struct Layer {
    visual: IDCompositionVisual,
    surface: Option<Surface>,
    visible: bool,
}

/// Everything that belongs to the GPU.
struct Canvas {
    gpu: Gpu,
    renderer: Renderer,
    composition: IDCompositionDevice,
    _target: IDCompositionTarget,
    layers: [Layer; 2],
    /// The texture DirectComposition handed out last, which is nearly always the next one as well.
    view: Option<(ID3D11Texture2D, ID3D11RenderTargetView)>,
}

pub struct Overlay {
    pub window: HWND,
    /// Missing after a long rest. The window stays, because every change of it affects the pointer.
    canvas: Option<Canvas>,
    screen: RECT,
    shown: bool,
    dirty: bool,
    /// A layer became visible. Newer topmost windows, such as menus, may cover it by now.
    appeared: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum LayerId {
    Caret = 0,
    Pointer = 1,
}

impl Canvas {
    fn new(window: HWND) -> Result<Self> {
        let gpu = Gpu::new(Adapter::Display)?;
        let renderer = Renderer::new(&gpu)?;
        unsafe {
            let composition: IDCompositionDevice =
                DCompositionCreateDevice(&gpu.device.cast::<IDXGIDevice>()?)?;
            let target = composition.CreateTargetForHwnd(window, true)?;
            let root = composition.CreateVisual()?;
            let layer = |above: Option<&IDCompositionVisual>| -> Result<Layer> {
                let visual = composition.CreateVisual()?;
                root.AddVisual(&visual, above.is_some(), above)?;
                Ok(Layer { visual, surface: None, visible: false })
            };
            let caret = layer(None)?;
            let pointer = layer(Some(&caret.visual))?;
            target.SetRoot(&root)?;
            Ok(Self { gpu, renderer, composition, _target: target, layers: [caret, pointer], view: None })
        }
    }
}

impl Overlay {
    pub fn new(window: HWND) -> Result<Self> {
        let mut overlay = Self {
            window,
            canvas: Some(Canvas::new(window)?),
            screen: RECT::default(),
            shown: false,
            dirty: false,
            appeared: false,
        };
        overlay.fit_screen();
        Ok(overlay)
    }

    pub fn is_open(&self) -> bool {
        self.canvas.is_some()
    }

    /// Lets go of the GPU. Some drivers keep a thread busy as long as anyone uses them.
    pub fn close(&mut self) {
        self.canvas = None;
        self.dirty = false;
    }

    /// The GPU, which takes a fifth of a second to open again after a long rest.
    pub fn gpu(&mut self) -> Result<&Gpu> {
        Ok(&self.canvas()?.gpu)
    }

    fn canvas(&mut self) -> Result<&mut Canvas> {
        if self.canvas.is_none() {
            self.canvas = Some(Canvas::new(self.window)?);
        }
        Ok(self.canvas.as_mut().expect("set above"))
    }

    /// Whether another GPU should draw by now.
    pub fn is_misplaced(&self) -> bool {
        self.canvas.as_ref().is_some_and(|c| c.gpu.is_misplaced())
    }

    /// Covers the current arrangement of displays.
    pub fn fit_screen(&mut self) {
        self.screen = virtual_screen();
        let s = self.screen;
        unsafe {
            let _ = SetWindowPos(
                self.window,
                Some(HWND_TOPMOST),
                s.left,
                s.top,
                s.right - s.left,
                s.bottom - s.top,
                SWP_NOACTIVATE | SWP_NOREDRAW,
            );
        }
    }

    /// Moves the overlay above windows that became topmost in the meantime.
    pub fn raise(&self) {
        if self.shown && self.is_covered() {
            unsafe {
                let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOREDRAW | SWP_NOSENDCHANGING;
                let _ = SetWindowPos(self.window, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
            }
        }
    }

    /// Changing the order of windows makes Windows look at the pointer again, so it is avoided
    /// unless a visible window really lies above.
    fn is_covered(&self) -> bool {
        let mut window = self.window;
        for _ in 0..200 {
            unsafe {
                match GetWindow(window, GW_HWNDPREV) {
                    Ok(above) if !above.is_invalid() => window = above,
                    _ => return false,
                }
                let mut rect = RECT::default();
                let visible = IsWindowVisible(window).as_bool() && GetWindowRect(window, &mut rect).is_ok();
                if visible && rect.right > rect.left && rect.bottom > rect.top {
                    return true;
                }
            }
        }
        false
    }

    /// Shows or removes the window itself. It stays in place while effects are enabled, even with
    /// nothing to draw: every change of its visibility makes Windows evaluate the pointer again,
    /// which brings back a pointer that a text field has hidden during typing.
    pub fn set_shown(&mut self, shown: bool) {
        if self.shown != shown {
            self.shown = shown;
            let _ = unsafe { ShowWindow(self.window, if shown { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
            self.raise();
        }
    }

    /// Draws a scene into a layer. An empty scene hides the layer.
    pub fn draw(&mut self, id: LayerId, scene: &Scene) -> Result<()> {
        let screen = Region {
            left: self.screen.left,
            top: self.screen.top,
            right: self.screen.right,
            bottom: self.screen.bottom,
        };
        let bounds = scene.bounds().intersect(screen);
        if bounds.is_empty() {
            return self.hide(id);
        }
        let (left, top) = (screen.left, screen.top);
        let Canvas { gpu, renderer, composition, layers, view, .. } = self.canvas()?;
        let layer = &mut layers[id as usize];
        let mut appeared = false;
        let fits =
            layer.surface.as_ref().is_some_and(|s| s.width >= bounds.width() && s.height >= bounds.height());
        unsafe {
            if !fits {
                let old = layer.surface.take().map_or((0, 0), |s| (s.width, s.height));
                let width = bounds.width().max(old.0).next_multiple_of(128);
                let height = bounds.height().max(old.1).next_multiple_of(128);
                let surface = composition.CreateSurface(
                    width,
                    height,
                    DXGI_FORMAT_B8G8R8A8_UNORM,
                    DXGI_ALPHA_MODE_PREMULTIPLIED,
                )?;
                layer.surface = Some(Surface { surface, width, height });
                layer.visible = false;
            }
            let surface = layer.surface.as_ref().expect("created above");
            // The whole surface is cleared, because its previous content belongs to another place.
            let size = (surface.width, surface.height);
            let mut offset = POINT::default();
            let texture: ID3D11Texture2D = surface.surface.BeginDraw(None, &mut offset)?;
            let drawn = view_of(gpu, view, texture)
                .and_then(|view| renderer.render(gpu, view, (offset.x, offset.y), size, bounds, scene));
            surface.surface.EndDraw()?;
            drawn?;
            // A fast movement leaves a large surface behind. Without the clip the compositor would blend
            // all of it, and everything below, for every small step that follows.
            let (right, bottom) = (bounds.width() as f32, bounds.height() as f32);
            layer.visual.SetClip2(&D2D_RECT_F { left: 0.0, top: 0.0, right, bottom })?;
            layer.visual.SetOffsetX2((bounds.left - left) as f32)?;
            layer.visual.SetOffsetY2((bounds.top - top) as f32)?;
            if !layer.visible {
                layer.visual.SetContent(&surface.surface)?;
                layer.visible = true;
                // The caret belongs to the foreground window, which has just been taken care of.
                appeared = id == LayerId::Pointer;
            }
        }
        self.appeared |= appeared;
        self.dirty = true;
        Ok(())
    }

    pub fn hide(&mut self, id: LayerId) -> Result<()> {
        let Some(canvas) = &mut self.canvas else { return Ok(()) };
        let layer = &mut canvas.layers[id as usize];
        if layer.visible {
            unsafe { layer.visual.SetContent(None)? };
            layer.visible = false;
            self.dirty = true;
        }
        Ok(())
    }

    /// Makes everything drawn since the last call visible at once.
    pub fn commit(&mut self) -> Result<()> {
        if let Some(canvas) = self.canvas.as_ref().filter(|_| self.dirty) {
            self.dirty = false;
            unsafe { canvas.composition.Commit()? };
            if std::mem::take(&mut self.appeared) {
                self.raise();
            }
        }
        Ok(())
    }

    /// Frees the memory of all surfaces.
    pub fn sleep(&mut self) -> Result<()> {
        self.hide(LayerId::Caret)?;
        self.hide(LayerId::Pointer)?;
        self.commit()?;
        if let Some(canvas) = &mut self.canvas {
            canvas.layers.iter_mut().for_each(|l| l.surface = None);
            canvas.view = None;
            canvas.renderer.release_targets();
            canvas.gpu.trim();
        }
        Ok(())
    }

    pub fn exclude_from_capture(&self, exclude: bool) {
        let affinity = if exclude { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
        let _ = unsafe { SetWindowDisplayAffinity(self.window, affinity) };
    }
}

/// Returns the known view of a texture or creates one.
fn view_of<'a>(
    gpu: &Gpu,
    known: &'a mut Option<(ID3D11Texture2D, ID3D11RenderTargetView)>,
    texture: ID3D11Texture2D,
) -> Result<&'a ID3D11RenderTargetView> {
    if known.as_ref().is_none_or(|(t, _)| *t != texture) {
        let mut view = None;
        unsafe { gpu.device.CreateRenderTargetView(&texture, None, Some(&mut view))? };
        *known = view.map(|view| (texture, view));
    }
    Ok(&known.as_ref().expect("set above").1)
}

/// Creates the window. `WS_EX_TRANSPARENT` together with `WS_EX_LAYERED` makes Windows skip it when
/// it looks for the target of any mouse input.
pub fn create_window() -> Result<HWND> {
    unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        match message {
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
            _ => DefWindowProcW(window, message, w, l),
        }
    }
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: glint_platform::cursors::instance(),
            lpszClassName: w!("Glint.Overlay"),
            ..Default::default()
        };
        RegisterClassW(&class);
        CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP
                | WS_EX_LAYERED
                | WS_EX_TRANSPARENT
                | WS_EX_TOPMOST
                | WS_EX_TOOLWINDOW
                | WS_EX_NOACTIVATE,
            class.lpszClassName,
            w!("Glint overlay"),
            WS_POPUP | WS_DISABLED,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(class.hInstance),
            None,
        )
    }
}
