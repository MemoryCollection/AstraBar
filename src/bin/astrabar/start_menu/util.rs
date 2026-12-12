use super::*;

pub fn point(lparam: LPARAM) -> (f32, f32) {
    (
        (lparam.0 as u32 & 0xffff) as i16 as f32,
        ((lparam.0 as u32 >> 16) & 0xffff) as i16 as f32,
    )
}

pub fn mouse_down() -> bool {
    unsafe {
        GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 || GetAsyncKeyState(VK_RBUTTON.0 as i32) < 0
    }
}
