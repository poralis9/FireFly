pub type PrintResult = Result<usize, String>;

#[cfg(windows)]
mod imp {
    use windows_sys::Win32::Foundation::{GlobalFree, HWND};
    use windows_sys::Win32::Graphics::Gdi::{
        BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, DeleteDC, GetDeviceCaps, HORZRES, LOGPIXELSX,
        PHYSICALHEIGHT, PHYSICALOFFSETX, PHYSICALOFFSETY, PHYSICALWIDTH, SRCCOPY, StretchDIBits, VERTRES,
    };
    use windows_sys::Win32::Storage::Xps::{DOCINFOW, EndDoc, EndPage, StartDocW, StartPage};
    use windows_sys::Win32::UI::Controls::Dialogs::{
        PD_ALLPAGES, PD_NOSELECTION, PD_PAGENUMS, PD_RETURNDC, PD_USEDEVMODECOPIESANDCOLLATE, PRINTDLGW, PrintDlgW,
    };
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use winit::window::Window;

    use super::PrintResult;
    use crate::ui::Ui;

    fn hwnd(window: &Window) -> HWND {
        match window.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => h.hwnd.get() as _,
            _ => std::ptr::null_mut(),
        }
    }

    pub fn print(window: &Window, ui: &mut Ui, title: &str) -> PrintResult {
        let total = ui.page_count();
        if total == 0 {
            return Ok(0);
        }
        unsafe {
            let mut pd: PRINTDLGW = std::mem::zeroed();
            pd.lStructSize = std::mem::size_of::<PRINTDLGW>() as u32;
            pd.hwndOwner = hwnd(window);
            pd.Flags = PD_RETURNDC | PD_NOSELECTION | PD_ALLPAGES | PD_USEDEVMODECOPIESANDCOLLATE;
            pd.nMinPage = 1;
            pd.nMaxPage = total.min(u16::MAX as usize) as u16;
            pd.nFromPage = 1;
            pd.nToPage = pd.nMaxPage;
            pd.nCopies = 1;
            if PrintDlgW(&mut pd) == 0 {
                return Ok(0);
            }
            let hdc = pd.hDC;
            let free = |pd: &PRINTDLGW| {
                if !pd.hDevMode.is_null() {
                    GlobalFree(pd.hDevMode);
                }
                if !pd.hDevNames.is_null() {
                    GlobalFree(pd.hDevNames);
                }
            };
            if hdc.is_null() {
                free(&pd);
                return Err("프린터를 열 수 없습니다".into());
            }
            let (first, last) = if pd.Flags & PD_PAGENUMS != 0 {
                (pd.nFromPage.max(1) as usize, (pd.nToPage as usize).min(total))
            } else {
                (1, total)
            };
            let copies = if pd.Flags & PD_USEDEVMODECOPIESANDCOLLATE != 0 { 1 } else { pd.nCopies.max(1) as usize };
            let name: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
            let di = DOCINFOW {
                cbSize: std::mem::size_of::<DOCINFOW>() as i32,
                lpszDocName: name.as_ptr(),
                lpszOutput: std::ptr::null(),
                lpszDatatype: std::ptr::null(),
                fwType: 0,
            };
            if StartDocW(hdc, &di) <= 0 {
                DeleteDC(hdc);
                free(&pd);
                return Err("인쇄를 시작하지 못했습니다".into());
            }
            let dpi = (GetDeviceCaps(hdc, LOGPIXELSX as i32).max(72) as f32).min(300.0);
            let (phys_w, phys_h) = (GetDeviceCaps(hdc, PHYSICALWIDTH as i32), GetDeviceCaps(hdc, PHYSICALHEIGHT as i32));
            let (off_x, off_y) = (GetDeviceCaps(hdc, PHYSICALOFFSETX as i32), GetDeviceCaps(hdc, PHYSICALOFFSETY as i32));
            let (phys_w, phys_h) = if phys_w > 0 && phys_h > 0 {
                (phys_w, phys_h)
            } else {
                (GetDeviceCaps(hdc, HORZRES as i32), GetDeviceCaps(hdc, VERTRES as i32))
            };
            let mut printed = 0;
            let mut error = None;
            'copies: for _ in 0..copies {
                for i in first - 1..last {
                    let Some((w, h, px)) = ui.render_page(i, dpi) else { continue };
                    if StartPage(hdc) <= 0 {
                        error = Some("쪽을 시작하지 못했습니다".to_string());
                        break 'copies;
                    }
                    let k = (phys_w as f32 / w as f32).min(phys_h as f32 / h as f32);
                    let (dw, dh) = ((w as f32 * k) as i32, (h as f32 * k) as i32);
                    let (dx, dy) = ((phys_w - dw) / 2 - off_x, (phys_h - dh) / 2 - off_y);
                    let mut bmi: BITMAPINFO = std::mem::zeroed();
                    bmi.bmiHeader = BITMAPINFOHEADER {
                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: w as i32,
                        biHeight: -(h as i32),
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB,
                        ..std::mem::zeroed()
                    };
                    StretchDIBits(hdc, dx, dy, dw, dh, 0, 0, w as i32, h as i32, px.as_ptr().cast(), &bmi, DIB_RGB_COLORS, SRCCOPY);
                    EndPage(hdc);
                    printed += 1;
                }
            }
            EndDoc(hdc);
            DeleteDC(hdc);
            free(&pd);
            match error {
                Some(e) => Err(e),
                None => Ok(printed),
            }
        }
    }
}

#[cfg(windows)]
pub fn print(window: &winit::window::Window, ui: &mut crate::ui::Ui, title: &str) -> PrintResult {
    imp::print(window, ui, title)
}

#[cfg(not(windows))]
pub fn print(_window: &winit::window::Window, _ui: &mut crate::ui::Ui, _title: &str) -> PrintResult {
    Err("이 운영체제에서는 아직 인쇄할 수 없습니다. PDF로 내보내 인쇄하세요.".into())
}
