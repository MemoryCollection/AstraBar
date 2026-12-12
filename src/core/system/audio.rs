//! 音量控制：Core Audio / MMDevice API。
//! 与 Orbit-C# AudioService 同一路径：直接读写系统默认输出设备音量，不 Hook 系统面板。
//! COM 线程亲和，每次调用自建 STA，用完即退（见 super::com）。

use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{eMultimedia, eRender, IMMDeviceEnumerator};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::core::GUID;

use super::com::ComApartment;

/// CLSID_MMDeviceEnumerator = {BCDE0395-E52F-467C-8E3D-C4579291692E}
const CLSID_MM_DEVICE_ENUMERATOR: GUID = GUID::from_u128(0xbcde0395_e52f_467c_8e3d_c4579291692e);

#[derive(Clone, Copy, Debug, Default)]
pub struct VolumeState {
    /// 0.0 ~ 1.0
    pub level: f32,
    pub muted: bool,
}

/// 在一次性 STA 里打开默认输出设备的音量端点并回调。
fn with_endpoint<T>(f: impl FnOnce(&IAudioEndpointVolume) -> windows::core::Result<T>) -> windows::core::Result<T> {
    let _apartment = ComApartment::enter();
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&CLSID_MM_DEVICE_ENUMERATOR, None, CLSCTX_ALL) }?;
    let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia) }?;
    let endpoint: IAudioEndpointVolume = unsafe { device.Activate(CLSCTX_ALL, None) }?;
    f(&endpoint)
}

pub fn get_volume() -> windows::core::Result<VolumeState> {
    with_endpoint(|ep| {
        let level = unsafe { ep.GetMasterVolumeLevelScalar() }?;
        let muted = unsafe { ep.GetMute() }?.as_bool();
        Ok(VolumeState { level, muted })
    })
}

/// 设置主音量（0.0 ~ 1.0），不改动静音状态。
pub fn set_volume(level: f32) -> windows::core::Result<()> {
    let level = level.clamp(0.0, 1.0);
    with_endpoint(|ep| unsafe { ep.SetMasterVolumeLevelScalar(level, std::ptr::null()) })
}

pub fn set_muted(muted: bool) -> windows::core::Result<()> {
    with_endpoint(|ep| unsafe { ep.SetMute(muted, std::ptr::null()) })
}
