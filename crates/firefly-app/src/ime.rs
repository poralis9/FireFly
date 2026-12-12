use winit::window::Window;

#[cfg(windows)]
pub fn complete_composition(window: &Window) {
    use windows_sys::Win32::UI::Input::Ime::{CPS_COMPLETE, ImmGetContext, ImmNotifyIME, ImmReleaseContext, NI_COMPOSITIONSTR};
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = window.window_handle() else { return };
    let RawWindowHandle::Win32(h) = handle.as_raw() else { return };
    let hwnd = h.hwnd.get() as windows_sys::Win32::Foundation::HWND;
    unsafe {
        let himc = ImmGetContext(hwnd);
        if !himc.is_null() {
            ImmNotifyIME(himc, NI_COMPOSITIONSTR, CPS_COMPLETE, 0);
            ImmReleaseContext(hwnd, himc);
        }
    }
}

#[cfg(not(windows))]
pub fn complete_composition(_window: &Window) {}
