//! COM 单元辅助：系统 API（Core Audio / WMI）调用在阻塞线程上自建 STA，用完即退。
//! windows-rs 的 COM 接口是线程亲和的，必须「初始化 → 创建 → 使用 → 释放 → 反初始化」在同一线程完成。

use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};

/// 进入 COM 单元；仅当本次调用真正初始化了 COM 时才在 Drop 里反初始化。
pub struct ComApartment {
    owned: bool,
}

impl ComApartment {
    pub fn enter() -> Self {
        // S_OK(0)=本次初始化；S_FALSE(1)=该线程已初始化过，不能重复释放。
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Self { owned: hr.0 == 0 }
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        if self.owned {
            unsafe { CoUninitialize() };
        }
    }
}
