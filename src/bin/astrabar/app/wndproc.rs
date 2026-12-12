use super::*;

thread_local! {
    pub static APP: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

pub unsafe extern "system" fn overlay_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let handled = APP.with(|cell| {
        let Ok(mut guard) = cell.try_borrow_mut() else {
            // 重入：菜单动作里 SendMessage 同步派发回 UI 线程时会走到这。
            diag::log("proc", format!("RE-ENTER hwnd={:?} msg=0x{:x}", hwnd, msg));
            return None;
        };
        let Some(app) = guard.as_mut() else {
            return None;
        };
        app.handle(hwnd, msg, wparam, lparam)
    });
    match handled {
        Some(result) => result,
        None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
