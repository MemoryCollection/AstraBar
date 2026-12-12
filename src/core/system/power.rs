//! 电源状态与 Win11 电源模式：GetSystemPowerStatus + powrprof!PowerSetActiveOverlayScheme。
//! 与 Orbit-C# PowerService 同一路径；overlay GUID 由注册表读取，切换无需管理员。

use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Power::{GetSystemPowerStatus, PowerSetActiveScheme, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
};
use windows::core::{GUID, PCSTR, PCWSTR};

const POWER_SCHEMES_KEY: &str = r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes";
const OVERLAY_AC_VALUE: &str = "ActiveOverlayAcPowerScheme";
const OVERLAY_DC_VALUE: &str = "ActiveOverlayDcPowerScheme";

/// 最佳能效 overlay（Settings 滑块最左）。
const OVERLAY_EFFICIENCY: GUID = GUID::from_u128(0x961cc777_2547_4f9d_8174_7d86181b8a7a);
/// 最佳性能 overlay（Settings 滑块最右）。
const OVERLAY_PERFORMANCE: GUID = GUID::from_u128(0xded574b5_45a0_4f42_8737_46345c09c238);

/// 该未文档化导出不在 powrprof.lib 里（只有 DLL 运行期导出），必须动态取地址。
/// 返回 None 表示系统版本没有这个导出（Win10 1709 之前），调用方走退路。
unsafe fn set_overlay_scheme(scheme: *const GUID) -> Option<u32> {
    let dll: Vec<u16> = "powrprof.dll\0".encode_utf16().collect();
    let module = LoadLibraryW(PCWSTR(dll.as_ptr())).ok()?;
    let name = b"PowerSetActiveOverlayScheme\0";
    let address = GetProcAddress(module, PCSTR(name.as_ptr()))?;
    // 故意不 FreeLibrary：模块留在进程内，函数指针全程有效（只需一次）。
    let function: unsafe extern "system" fn(*const GUID) -> u32 = std::mem::transmute(address);
    Some(function(scheme))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PowerMode {
    BestEfficiency,
    #[default]
    Balanced,
    BestPerformance,
    Unknown,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PowerState {
    pub on_ac: bool,
    pub battery_percent: u8,
    pub battery_available: bool,
    pub mode: PowerMode,
}

fn mode_from_guid(guid: &GUID) -> PowerMode {
    if *guid == GUID::zeroed() {
        PowerMode::Balanced
    } else if *guid == OVERLAY_EFFICIENCY {
        PowerMode::BestEfficiency
    } else if *guid == OVERLAY_PERFORMANCE {
        PowerMode::BestPerformance
    } else {
        PowerMode::Unknown
    }
}

fn guid_from_text(text: &str) -> Option<GUID> {
    let hex: String = text.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if hex.len() != 32 {
        return None;
    }
    u128::from_str_radix(&hex, 16).ok().map(GUID::from_u128)
}

/// 读当前 overlay GUID：插电用 Ac 值，电池用 Dc 值。
fn read_overlay_guid(on_ac: bool) -> Option<GUID> {
    let key_path: Vec<u16> = POWER_SCHEMES_KEY.encode_utf16().chain(std::iter::once(0)).collect();
    let value_name = if on_ac { OVERLAY_AC_VALUE } else { OVERLAY_DC_VALUE };
    let value_name: Vec<u16> = value_name.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, PCWSTR(key_path.as_ptr()), None, KEY_READ, &mut key).is_err() {
            return None;
        }
        let mut size = 0u32;
        let rc = RegQueryValueExW(
            key,
            PCWSTR(value_name.as_ptr()),
            None,
            None,
            None,
            Some(&mut size),
        );
        if !rc.is_ok() || size == 0 || size > 4096 {
            let _ = RegCloseKey(key);
            return None;
        }
        let mut buffer = vec![0u8; size as usize];
        let rc = RegQueryValueExW(
            key,
            PCWSTR(value_name.as_ptr()),
            None,
            None,
            Some(buffer.as_mut_ptr()),
            Some(&mut size),
        );
        let _ = RegCloseKey(key);
        if !rc.is_ok() {
            return None;
        }
        let units = (size as usize / 2).min(buffer.len() / 2);
        let text = String::from_utf16_lossy(&{
            let words: Vec<u16> = (0..units)
                .map(|i| u16::from_le_bytes([buffer[i * 2], buffer[i * 2 + 1]]))
                .collect();
            words
        });
        guid_from_text(text.trim())
    }
}

fn system_state() -> SYSTEM_POWER_STATUS {
    let mut status = SYSTEM_POWER_STATUS::default();
    unsafe {
        let _ = GetSystemPowerStatus(&mut status);
    }
    status
}

pub fn get_state() -> PowerState {
    let status = system_state();
    let on_ac = status.ACLineStatus == 1;
    let battery_available = status.ACLineStatus != 255 && status.BatteryLifePercent != 255;
    PowerState {
        on_ac,
        battery_percent: status.BatteryLifePercent.min(100),
        battery_available,
        mode: read_overlay_guid(on_ac)
            .as_ref()
            .map(mode_from_guid)
            .unwrap_or(PowerMode::Balanced),
    }
}

fn target_guid(mode: PowerMode) -> Option<GUID> {
    match mode {
        PowerMode::BestEfficiency => Some(OVERLAY_EFFICIENCY),
        PowerMode::BestPerformance => Some(OVERLAY_PERFORMANCE),
        PowerMode::Balanced => Some(GUID::zeroed()),
        PowerMode::Unknown => None,
    }
}

/// 切换电源模式。优先 overlay API（无需管理员），失败退回 PowerSetActiveScheme。
pub fn set_mode(mode: PowerMode) -> Result<(), String> {
    let target = target_guid(mode).ok_or_else(|| "未知电源模式".to_string())?;
    let hr = unsafe { set_overlay_scheme(&target) }.unwrap_or(1);
    if hr == 0 {
        return Ok(());
    }
    if mode != PowerMode::Balanced {
        let rc = unsafe { PowerSetActiveScheme(None, Some(&target)) };
        if rc.is_ok() {
            return Ok(());
        }
    }
    Err(format!("电源模式切换失败：0x{hr:08X}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_overlay_guid_text() {
        let text = "{961cc777-2547-4f9d-8174-7d86181b8a7a}";
        let guid = guid_from_text(text).expect("应能解析带花括号的 GUID");
        assert_eq!(guid, OVERLAY_EFFICIENCY);
        assert_eq!(mode_from_guid(&guid), PowerMode::BestEfficiency);
        assert_eq!(mode_from_guid(&GUID::zeroed()), PowerMode::Balanced);
        assert!(guid_from_text("not-a-guid").is_none());
    }
}
