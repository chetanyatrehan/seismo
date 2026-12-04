//! Prototype C: plain Win32 window, drawn with Direct2D and DirectWrite.
//!
//! No UI framework: the window, layout, text and graph are all drawn by hand. This is the
//! smallest possible app, and also the most work per feature (no widgets, no layout
//! engine, no accessibility tree unless we write UI Automation support ourselves).

#![windows_subsystem = "windows"]

use std::cell::RefCell;

use proto_common::{HISTORY, Sampler, format_mb, palette};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D_SIZE_U, D2D1_COLOR_F};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
};
use windows::Win32::Graphics::Gdi::{InvalidateRect, ValidateRect};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem, GetDpiForWindow,
    SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DispatchMessageW,
    GetClientRect, GetMessageW, IDC_ARROW, LoadCursorW, MSG, PostQuitMessage, RegisterClassW,
    SWP_NOACTIVATE, SWP_NOZORDER, SetTimer, SetWindowPos, TranslateMessage, WINDOW_EX_STYLE,
    WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_PAINT, WM_SIZE, WM_TIMER, WNDCLASSW,
    WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};
use windows::core::{Result, w};
use windows_numerics::Vector2;

struct Brushes {
    paper: ID2D1SolidColorBrush,
    sheet: ID2D1SolidColorBrush,
    ink: ID2D1SolidColorBrush,
    ink2: ID2D1SolidColorBrush,
    rule_fine: ID2D1SolidColorBrush,
    rule: ID2D1SolidColorBrush,
    rule_strong: ID2D1SolidColorBrush,
    red: ID2D1SolidColorBrush,
}

struct Fonts {
    title: IDWriteTextFormat,
    label: IDWriteTextFormat,
    ui: IDWriteTextFormat,
    mono: IDWriteTextFormat,
    mono_right: IDWriteTextFormat,
    big: IDWriteTextFormat,
}

struct App {
    factory: ID2D1Factory,
    fonts: Fonts,
    target: Option<(ID2D1HwndRenderTarget, Brushes)>,
    sampler: Sampler,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn color(rgb: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 0xff) as f32 / 255.0,
        g: ((rgb >> 8) & 0xff) as f32 / 255.0,
        b: (rgb & 0xff) as f32 / 255.0,
        a: 1.0,
    }
}

fn rect(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}

fn text_format(
    dw: &IDWriteFactory,
    family: windows::core::PCWSTR,
    size: f32,
    weight: DWRITE_FONT_WEIGHT,
    align: DWRITE_TEXT_ALIGNMENT,
) -> Result<IDWriteTextFormat> {
    // SAFETY: `family` and the locale are static wide strings from `w!`; the factory is a
    // valid COM object for the duration of the call.
    let f = unsafe {
        dw.CreateTextFormat(
            family,
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!("en-us"),
        )?
    };
    // SAFETY: `f` was just created and is a valid text format.
    unsafe {
        f.SetTextAlignment(align)?;
        f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
    }
    Ok(f)
}

impl App {
    fn new() -> Result<Self> {
        // SAFETY: plain factory constructors with no pointer arguments.
        let factory: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        // SAFETY: as above.
        let dw: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let ui = w!("Segoe UI Variable Text");
        let mono = w!("Consolas");
        let fonts = Fonts {
            title: text_format(
                &dw,
                w!("Segoe UI Variable Display"),
                20.0,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?,
            label: text_format(
                &dw,
                ui,
                11.0,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?,
            ui: text_format(
                &dw,
                ui,
                13.0,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?,
            mono: text_format(
                &dw,
                mono,
                12.5,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?,
            mono_right: text_format(
                &dw,
                mono,
                12.5,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
            )?,
            big: text_format(
                &dw,
                mono,
                22.0,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?,
        };
        Ok(Self {
            factory,
            fonts,
            target: None,
            sampler: Sampler::new(),
        })
    }

    fn ensure_target(&mut self, hwnd: HWND) -> Result<()> {
        if self.target.is_some() {
            return Ok(());
        }
        let mut rc = RECT::default();
        // SAFETY: `hwnd` is our live window and `rc` is a live local.
        unsafe { GetClientRect(hwnd, &mut rc)? };
        let props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd,
            pixelSize: D2D_SIZE_U {
                width: (rc.right - rc.left) as u32,
                height: (rc.bottom - rc.top) as u32,
            },
            presentOptions: D2D1_PRESENT_OPTIONS_NONE,
        };
        // SAFETY: both property structs are live locals; the factory is valid.
        let rt = unsafe {
            self.factory
                .CreateHwndRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES::default(), &props)?
        };
        // SAFETY: `hwnd` is our live window.
        let dpi = unsafe { GetDpiForWindow(hwnd) } as f32;
        // SAFETY: `rt` was just created.
        unsafe { rt.SetDpi(dpi, dpi) };
        let brush = |rgb| -> Result<ID2D1SolidColorBrush> {
            // SAFETY: the colour is a live temporary; `rt` is valid.
            unsafe { rt.CreateSolidColorBrush(&color(rgb), None) }
        };
        let brushes = Brushes {
            paper: brush(palette::PAPER)?,
            sheet: brush(palette::SHEET)?,
            ink: brush(palette::INK)?,
            ink2: brush(palette::INK_2)?,
            rule_fine: brush(palette::RULE_FINE)?,
            rule: brush(palette::RULE)?,
            rule_strong: brush(palette::RULE_STRONG)?,
            red: brush(palette::RED)?,
        };
        self.target = Some((rt, brushes));
        Ok(())
    }

    fn paint(&mut self, hwnd: HWND) -> Result<()> {
        self.ensure_target(hwnd)?;
        let (rt, b) = self.target.as_ref().expect("target was just created");
        let f = &self.fonts;
        let s = &self.sampler;
        let text =
            |t: &str, fmt: &IDWriteTextFormat, r: D2D_RECT_F, brush: &ID2D1SolidColorBrush| {
                let wide: Vec<u16> = t.encode_utf16().collect();
                // SAFETY: `wide` and `r` are live locals; the format and brush belong to `rt`.
                unsafe {
                    rt.DrawText(
                        &wide,
                        fmt,
                        &r,
                        brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    )
                };
            };
        // SAFETY: every call below draws on `rt` between BeginDraw and EndDraw with brushes
        // and formats created for it; all rectangles and points are plain values.
        unsafe {
            let size = rt.GetSize();
            let (w, h) = (size.width, size.height);
            rt.BeginDraw();
            rt.Clear(Some(&color(palette::PAPER)));

            text("Live", &f.title, rect(20.0, 10.0, 200.0, 44.0), &b.ink);
            text(
                &format!("every 1 s · {} processes", s.process_count),
                &f.mono,
                rect(80.0, 12.0, 500.0, 44.0),
                &b.ink2,
            );

            // CPU strip: number on the left, trace on ruled paper on the right.
            let (sx, sy, sw, sh) = (20.0, 54.0, w - 40.0, 110.0);
            rt.FillRectangle(&rect(sx, sy, sx + sw, sy + sh), &b.sheet);
            rt.DrawRectangle(
                &rect(sx + 0.5, sy + 0.5, sx + sw - 0.5, sy + sh - 0.5),
                &b.rule_strong,
                1.0,
                None,
            );
            text(
                "CPU",
                &f.label,
                rect(sx + 12.0, sy + 8.0, sx + 150.0, sy + 26.0),
                &b.ink2,
            );
            text(
                &format!("{:.0} %", s.total_cpu),
                &f.big,
                rect(sx + 12.0, sy + 28.0, sx + 160.0, sy + 60.0),
                &b.ink,
            );
            let (gx, gy, gw, gh) = (sx + 170.0, sy + 12.0, sw - 182.0, sh - 24.0);
            rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
            for i in 0..=24 {
                let x = gx + gw * i as f32 / 24.0;
                let brush = if i % 6 == 0 { &b.rule } else { &b.rule_fine };
                rt.DrawLine(
                    Vector2 { X: x, Y: gy },
                    Vector2 { X: x, Y: gy + gh },
                    brush,
                    1.0,
                    None,
                );
            }
            for i in 0..=4 {
                let y = gy + gh * i as f32 / 4.0;
                rt.DrawLine(
                    Vector2 { X: gx, Y: y },
                    Vector2 { X: gx + gw, Y: y },
                    if i % 2 == 0 { &b.rule } else { &b.rule_fine },
                    1.0,
                    None,
                );
            }
            rt.SetAntialiasMode(
                windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            );
            let pt = |i: usize, v: f32| Vector2 {
                X: gx + gw * i as f32 / (HISTORY - 1) as f32,
                Y: gy + gh - v.clamp(0.0, 100.0) / 100.0 * gh,
            };
            for (i, pair) in s
                .cpu_history
                .iter()
                .collect::<Vec<_>>()
                .windows(2)
                .enumerate()
            {
                rt.DrawLine(pt(i, *pair[0]), pt(i + 1, *pair[1]), &b.ink, 1.25, None);
            }
            let last = pt(HISTORY - 1, *s.cpu_history.back().unwrap_or(&0.0));
            rt.FillEllipse(
                &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                    point: Vector2 {
                        X: last.X - 1.5,
                        Y: last.Y,
                    },
                    radiusX: 2.5,
                    radiusY: 2.5,
                },
                &b.red,
            );

            // Table of apps.
            let (tx, ty) = (20.0, 178.0);
            let tw = w - 40.0;
            rt.FillRectangle(&rect(tx, ty, tx + tw, h - 20.0), &b.sheet);
            rt.DrawRectangle(
                &rect(tx + 0.5, ty + 0.5, tx + tw - 0.5, h - 20.5),
                &b.rule_strong,
                1.0,
                None,
            );
            let cols = [tx + tw - 330.0, tx + tw - 200.0, tx + tw - 12.0];
            text(
                "NAME",
                &f.label,
                rect(tx + 12.0, ty, tx + 300.0, ty + 30.0),
                &b.ink2,
            );
            for (label, right) in [("PROCS", cols[0]), ("CPU", cols[1]), ("MEMORY", cols[2])] {
                text(
                    label,
                    &f.label,
                    rect(right - 70.0, ty, right, ty + 30.0),
                    &b.ink2,
                );
            }
            rt.DrawLine(
                Vector2 {
                    X: tx,
                    Y: ty + 30.5,
                },
                Vector2 {
                    X: tx + tw,
                    Y: ty + 30.5,
                },
                &b.rule_strong,
                1.0,
                None,
            );
            let mut y = ty + 31.0;
            for app in &s.apps {
                if y + 28.0 > h - 22.0 {
                    break;
                }
                text(
                    &app.name,
                    &f.ui,
                    rect(tx + 12.0, y, cols[0] - 90.0, y + 28.0),
                    &b.ink,
                );
                text(
                    &app.processes.to_string(),
                    &f.mono_right,
                    rect(cols[0] - 80.0, y, cols[0], y + 28.0),
                    &b.ink,
                );
                let hot = app.cpu >= 25.0;
                text(
                    &format!("{:.1}%", app.cpu),
                    &f.mono_right,
                    rect(cols[1] - 100.0, y, cols[1], y + 28.0),
                    if hot { &b.red } else { &b.ink },
                );
                text(
                    &format_mb(app.memory_mb),
                    &f.mono_right,
                    rect(cols[2] - 120.0, y, cols[2], y + 28.0),
                    &b.ink,
                );
                rt.DrawLine(
                    Vector2 { X: tx, Y: y + 28.5 },
                    Vector2 {
                        X: tx + tw,
                        Y: y + 28.5,
                    },
                    &b.rule_fine,
                    1.0,
                    None,
                );
                y += 28.0;
            }
            let _ = &b.paper;
            if rt.EndDraw(None, None).is_err() {
                // The device was lost (for example a driver update); recreate on the next paint.
                self.target = None;
            }
        }
        proto_common::report_first_frame();
        Ok(())
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            APP.with_borrow_mut(|app| {
                if let Some(app) = app {
                    let _ = app.paint(hwnd);
                }
            });
            // SAFETY: `hwnd` is our live window; validating tells Windows the paint is done.
            let _ = unsafe { ValidateRect(Some(hwnd), None) };
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_SIZE => {
            APP.with_borrow_mut(|app| {
                if let Some((rt, _)) = app.as_ref().and_then(|a| a.target.as_ref()) {
                    let size = D2D_SIZE_U {
                        width: (lparam.0 & 0xffff) as u32,
                        height: ((lparam.0 >> 16) & 0xffff) as u32,
                    };
                    // SAFETY: `rt` is valid and `size` is a live local.
                    let _ = unsafe { rt.Resize(&size) };
                }
            });
            LRESULT(0)
        }
        WM_TIMER => {
            APP.with_borrow_mut(|app| {
                if let Some(app) = app {
                    app.sampler.sample();
                }
            });
            // SAFETY: `hwnd` is our live window.
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            LRESULT(0)
        }
        WM_DPICHANGED => {
            // SAFETY: for WM_DPICHANGED, lparam points to the suggested window RECT.
            let r = unsafe { *(lparam.0 as *const RECT) };
            // SAFETY: `hwnd` is our live window.
            let _ = unsafe {
                SetWindowPos(
                    hwnd,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                )
            };
            APP.with_borrow_mut(|app| {
                if let Some((rt, _)) = app.as_ref().and_then(|a| a.target.as_ref()) {
                    let dpi = (wparam.0 & 0xffff) as f32;
                    // SAFETY: `rt` is valid.
                    unsafe { rt.SetDpi(dpi, dpi) };
                }
            });
            LRESULT(0)
        }
        WM_DESTROY => {
            // SAFETY: ends the message loop of this thread.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        // SAFETY: forwards the unchanged message to the default handler.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn main() -> Result<()> {
    // SAFETY: called once, before any window exists.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    APP.with_borrow_mut(|app| -> Result<()> {
        *app = Some(App::new()?);
        Ok(())
    })?;
    // SAFETY: a null module name returns this exe's handle.
    let instance = unsafe { GetModuleHandleW(None)? };
    let class = w!("SeismoPrototypeWin32");
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wndproc),
        hInstance: instance.into(),
        // SAFETY: loads a system cursor; no module handle needed.
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW)? },
        lpszClassName: class,
        ..Default::default()
    };
    // SAFETY: `wc` is a live local whose strings are static.
    if unsafe { RegisterClassW(&wc) } == 0 {
        return Err(windows::core::Error::from_thread());
    }
    // SAFETY: reads the system DPI; no arguments.
    let scale = unsafe { GetDpiForSystem() } as f32 / 96.0;
    // SAFETY: the class was registered above and all strings are static.
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class,
            w!("Seismo prototype: Win32 + Direct2D"),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            (960.0 * scale) as i32,
            (680.0 * scale) as i32,
            None,
            None,
            Some(instance.into()),
            None,
        )?
    };
    // SAFETY: `hwnd` is the window just created; no callback, so WM_TIMER is posted.
    unsafe { SetTimer(Some(hwnd), 1, 1000, None) };
    let mut msg = MSG::default();
    // SAFETY: standard message loop on the thread that owns the window.
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}
