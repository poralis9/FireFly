use std::path::PathBuf;

use winit::window::Window;

#[cfg(windows)]
mod imp {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::{Path, PathBuf};

    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, GetSaveFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT,
        OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use winit::window::Window;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn hwnd(window: &Window) -> windows_sys::Win32::Foundation::HWND {
        match window.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => h.hwnd.get() as _,
            _ => std::ptr::null_mut(),
        }
    }

    pub fn run(
        window: &Window,
        save: bool,
        filter: &str,
        title: &str,
        initial: Option<&Path>,
        index: u32,
        default_ext: &str,
    ) -> Option<PathBuf> {
        let filter: Vec<u16> = filter.encode_utf16().chain([0, 0]).collect();
        let mut buf = vec![0u16; 32 * 1024];
        let mut dir: Vec<u16> = Vec::new();
        if let Some(p) = initial {
            if let Some(name) = p.file_name() {
                let n: Vec<u16> = name.encode_wide().collect();
                let k = n.len().min(buf.len() - 1);
                buf[..k].copy_from_slice(&n[..k]);
            }
            if let Some(parent) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
                dir = parent.as_os_str().encode_wide().chain([0]).collect();
            }
        }
        let title = wide(title);
        let ext = wide(default_ext);
        unsafe {
            let mut ofn: OPENFILENAMEW = std::mem::zeroed();
            ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
            ofn.hwndOwner = hwnd(window);
            ofn.lpstrFilter = filter.as_ptr();
            ofn.nFilterIndex = index.max(1);
            ofn.lpstrFile = buf.as_mut_ptr();
            ofn.nMaxFile = buf.len() as u32;
            ofn.lpstrTitle = title.as_ptr();
            if !dir.is_empty() {
                ofn.lpstrInitialDir = dir.as_ptr();
            }
            ofn.Flags = OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST;
            let ok = if save {
                ofn.Flags |= OFN_OVERWRITEPROMPT;
                ofn.lpstrDefExt = ext.as_ptr();
                GetSaveFileNameW(&mut ofn)
            } else {
                ofn.Flags |= OFN_FILEMUSTEXIST;
                GetOpenFileNameW(&mut ofn)
            };
            if ok == 0 {
                return None;
            }
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(PathBuf::from(std::ffi::OsString::from_wide(&buf[..len])))
    }
}

pub fn open(window: &Window) -> Option<PathBuf> {
    pick(window, "한글 문서 (*.hwpx; *.hwp)\0*.hwpx;*.hwp\0모든 파일 (*.*)\0*.*", "열기")
}

pub fn open_picture(window: &Window) -> Option<PathBuf> {
    pick(
        window,
        "그림 (*.png; *.jpg; *.jpeg; *.bmp; *.gif)\0*.png;*.jpg;*.jpeg;*.bmp;*.gif\0모든 파일 (*.*)\0*.*",
        "그림 넣기",
    )
}

fn pick(window: &Window, filter: &str, title: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        imp::run(window, false, filter, title, None, 1, "")
    }
    #[cfg(not(windows))]
    {
        let _ = (window, filter, title);
        None
    }
}

pub fn save(window: &Window, initial: Option<&std::path::Path>) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let hwp = initial.and_then(|p| p.extension()).is_some_and(|e| e.eq_ignore_ascii_case("hwp"));
        imp::run(
            window,
            true,
            "한글 문서 HWPX (*.hwpx)\0*.hwpx\0한글 문서 HWP (*.hwp)\0*.hwp",
            "다른 이름으로 저장",
            initial,
            if hwp { 2 } else { 1 },
            if hwp { "hwp" } else { "hwpx" },
        )
    }
    #[cfg(not(windows))]
    {
        let _ = (window, initial);
        None
    }
}

pub fn save_pdf(window: &Window, initial: Option<&std::path::Path>) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        imp::run(window, true, "PDF 문서 (*.pdf)\0*.pdf", "PDF로 내보내기", initial, 1, "pdf")
    }
    #[cfg(not(windows))]
    {
        let _ = (window, initial);
        None
    }
}

pub const AVAILABLE: bool = cfg!(windows);
