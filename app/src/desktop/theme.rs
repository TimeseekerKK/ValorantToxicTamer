//! Keep Win32 dialog navigation, default actions and accessibility semantics.
//! Painting has no dependency on the (possibly borrowed) desktop state.
use super::*;
#[cfg(test)]
mod tests;
use vtt_ui::palette::*;
use windows::Win32::{
    Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
    UI::{
        Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
        Input::KeyboardAndMouse::GetFocus,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
    },
};

pub(super) const fn color(rgb: u32) -> COLORREF {
    COLORREF(rgb.swap_bytes() >> 8)
}

fn use_dark() -> bool {
    let mut info = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            info.cbSize,
            Some((&raw mut info).cast()),
            Default::default(),
        )
        .is_ok()
            && !info.dwFlags.contains(HCF_HIGHCONTRASTON)
    }
}

pub(super) fn install(hwnd: HWND) {
    configure(hwnd, use_dark());
}

fn configure(hwnd: HWND, dark: bool) {
    unsafe {
        if !SetWindowSubclass(hwnd, Some(dialog), 1, dark as usize).as_bool() {
            return;
        }
        let flag: i32 = 0;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const flag).cast(),
            size_of_val(&flag) as u32,
        );
        let mut next = GetWindow(hwnd, GW_CHILD);
        while let Ok(child) = next {
            next = GetWindow(child, GW_HWNDNEXT);
            let mut class = [0; 16];
            let len = GetClassNameW(child, &mut class) as usize;
            let combo = &class[..len] == w!("ComboBox").as_wide();
            let edit = &class[..len] == w!("Edit").as_wide()
                && GetWindowLongW(child, GWL_STYLE) & ES_MULTILINE == 0;
            if edit || combo || &class[..len] == w!("Button").as_wide() {
                let callback: windows::Win32::UI::Shell::SUBCLASSPROC = if edit {
                    Some(edit_frame)
                } else {
                    Some(control)
                };
                if dark {
                    let _ = SetWindowSubclass(child, callback, 1, combo as usize);
                } else {
                    let _ = RemoveWindowSubclass(child, callback, 1);
                }
            }
        }
        let _ = RedrawWindow(
            Some(hwnd),
            None,
            None,
            RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_FRAME,
        );
    }
}

fn brush(dc: HDC, rgb: u32) -> HBRUSH {
    unsafe {
        SetDCBrushColor(dc, color(rgb));
        HBRUSH(GetStockObject(DC_BRUSH).0)
    }
}

unsafe extern "system" fn dialog(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    dark: usize,
) -> LRESULT {
    unsafe {
        match msg {
            WM_NCDESTROY => {
                let _ = RemoveWindowSubclass(hwnd, Some(dialog), id);
            }
            WM_SETTINGCHANGE => install(hwnd),
            WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX
                if dark != 0 =>
            {
                let dc = HDC(w.0 as _);
                // Read-only edit controls also send WM_CTLCOLORSTATIC.
                let item = if msg == WM_CTLCOLORDLG {
                    0
                } else {
                    GetDlgCtrlID(HWND(l.0 as _))
                };
                let background = match msg {
                    WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => FIELD,
                    WM_CTLCOLORSTATIC if item == 10 => PANEL,
                    WM_CTLCOLORSTATIC if item == 19 => FIELD,
                    _ => BG,
                };
                let ink = match item {
                    90 | 91 => MUTED,
                    18 => MINT,
                    _ => INK,
                };
                SetTextColor(dc, color(ink));
                SetBkColor(dc, color(background));
                return LRESULT(brush(dc, background).0 as isize);
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, w, l)
    }
}

// Only cover the recessed frame. The native edit owns its text, caret and IME.
unsafe extern "system" fn edit_frame(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        if msg == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(edit_frame), id);
        }
        let result = DefSubclassProc(hwnd, msg, w, l);
        let printing = msg == WM_PRINT && l.0 as i32 & PRF_NONCLIENT != 0;
        if printing || matches!(msg, WM_NCPAINT | WM_SETFOCUS | WM_KILLFOCUS) {
            let mut rect = RECT::default();
            let mut origin = POINT::default();
            if GetWindowRect(hwnd, &mut rect).is_ok() && ClientToScreen(hwnd, &mut origin).as_bool()
            {
                let edge = (origin.x - rect.left).min(origin.y - rect.top);
                let _ = OffsetRect(&mut rect, -rect.left, -rect.top);
                let dc = if printing {
                    HDC(w.0 as _)
                } else {
                    GetWindowDC(Some(hwnd))
                };
                if !dc.is_invalid() {
                    let saved = SaveDC(dc);
                    for i in 0..edge {
                        let rgb = if i > 0 {
                            FIELD
                        } else if GetFocus() == hwnd {
                            MINT
                        } else {
                            LINE
                        };
                        FrameRect(dc, &rect, brush(dc, rgb));
                        let _ = InflateRect(&mut rect, -1, -1);
                    }
                    let _ = RestoreDC(dc, saved);
                    if !printing {
                        ReleaseDC(Some(hwnd), dc);
                    }
                }
            }
        }
        result
    }
}

unsafe extern "system" fn control(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    combo: usize,
) -> LRESULT {
    unsafe {
        match msg {
            WM_NCDESTROY => {
                let _ = RemoveWindowSubclass(hwnd, Some(control), id);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT | WM_PRINTCLIENT => {
                let mut paint = PAINTSTRUCT::default();
                let dc = if w.0 == 0 {
                    BeginPaint(hwnd, &mut paint)
                } else {
                    HDC(w.0 as _)
                };
                if !dc.is_invalid() {
                    let saved = SaveDC(dc);
                    draw(hwnd, dc, combo != 0);
                    let _ = RestoreDC(dc, saved);
                }
                if w.0 == 0 {
                    let _ = EndPaint(hwnd, &paint);
                }
                return LRESULT(0);
            }
            // Classic controls sometimes paint directly during these messages.
            WM_SETFOCUS | WM_KILLFOCUS | WM_ENABLE | WM_SETTEXT | BM_SETCHECK | BM_SETSTATE
            | BM_SETSTYLE | CB_SETCURSEL | CB_SHOWDROPDOWN | WM_KEYDOWN | WM_LBUTTONUP => {
                let result = DefSubclassProc(hwnd, msg, w, l);
                if IsWindow(Some(hwnd)).as_bool() {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                return result;
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, w, l)
    }
}

fn draw(hwnd: HWND, dc: HDC, combo: bool) {
    unsafe {
        let mut bounds = RECT::default();
        if GetClientRect(hwnd, &mut bounds).is_err() {
            return;
        }
        let height = bounds.bottom;
        let width = bounds.right;
        let style = GetWindowLongW(hwnd, GWL_STYLE);
        let disabled = style & WS_DISABLED.0 as i32 != 0;
        let focus = GetFocus() == hwnd;
        let check = !combo && style & BS_TYPEMASK == BS_AUTOCHECKBOX;
        let primary = !combo && style & BS_TYPEMASK == BS_DEFPUSHBUTTON;
        let state = |msg| SendMessageW(hwnd, msg, None, None).0 as u32;
        let pressed = !combo && state(BM_GETSTATE) & BST_PUSHED != 0;
        let surface = if check {
            BG
        } else if disabled {
            PANEL
        } else if pressed {
            LINE
        } else if primary {
            MINT
        } else {
            FIELD
        };
        let ink = if disabled {
            MUTED
        } else if surface == MINT {
            FIELD
        } else if GetDlgCtrlID(hwnd) == 3 {
            0xd92b3b
        } else {
            INK
        };
        let font = SendMessageW(hwnd, WM_GETFONT, None, None);
        if font.0 != 0 {
            SelectObject(dc, HGDIOBJ(font.0 as _));
        }
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, color(ink));
        FillRect(dc, &bounds, brush(dc, surface));

        let unit = (GetDpiForWindow(hwnd).max(96) as i32 + 48) / 96;
        let stroke = |points: [POINT; 3], rgb| {
            SelectObject(dc, GetStockObject(DC_PEN));
            SetDCPenColor(dc, color(rgb));
            for offset in 0..=unit {
                let _ = Polyline(
                    dc,
                    &points.map(|p| POINT {
                        x: p.x,
                        y: p.y + offset,
                    }),
                );
            }
        };
        let mut label = bounds;
        let mut format = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS;
        if check {
            let size = height * 2 / 3;
            let top = (height - size) / 2;
            let square = RECT {
                left: unit,
                top,
                right: unit + size,
                bottom: top + size,
            };
            let checked = state(BM_GETCHECK) == 1;
            let edge = if disabled {
                MUTED
            } else if checked || focus {
                MINT
            } else {
                INK
            };
            FillRect(dc, &square, brush(dc, if checked { edge } else { FIELD }));
            FrameRect(dc, &square, brush(dc, edge));
            if checked {
                let point = |x, y| POINT {
                    x: unit + x * size / 10,
                    y: top + y * size / 10,
                };
                stroke([point(2, 5), point(4, 7), point(8, 2)], FIELD);
            }
            label.left = size + height / 2;
        } else if combo {
            label.left = height / 3;
            label.right -= height;
            let x = width - height / 2;
            let y = height / 2;
            let d = (height / 6).max(2);
            stroke(
                [
                    POINT {
                        x: x - d,
                        y: y - d / 2,
                    },
                    POINT { x, y: y + d / 2 },
                    POINT {
                        x: x + d,
                        y: y - d / 2,
                    },
                ],
                ink,
            );
        } else {
            format |= DT_CENTER;
        }
        if focus {
            FrameRect(dc, &bounds, brush(dc, if primary { INK } else { MINT }));
            if primary {
                let _ = InflateRect(&mut bounds, -unit, -unit);
                FrameRect(dc, &bounds, brush(dc, BG));
            }
        } else if !check {
            FrameRect(dc, &bounds, brush(dc, if primary { MINT } else { LINE }));
        }
        // All captions are fixed resources or category names (at most 40 scalars).
        let mut buffer = [0; 256];
        let len = GetWindowTextW(hwnd, &mut buffer) as usize;
        if len > 0 {
            DrawTextW(dc, &mut buffer[..len], &mut label, format);
        }
    }
}
