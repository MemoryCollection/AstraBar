//! 亮度控制：内屏走 WMI（WmiMonitorBrightnessMethods），外接屏走 DDC/CI（dxva2）。
//! 与 Orbit-C# BrightnessService 同一路径。COM 部分每次调用自建 STA（见 super::com）。

use std::ptr;

use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, SetMonitorBrightness, PHYSICAL_MONITOR,
};
use windows::Win32::Foundation::LPARAM;
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
use windows::Win32::System::Com::{CoCreateInstance, CoSetProxyBlanket, CLSCTX_ALL};
use windows::Win32::System::Com::{
    EOLE_AUTHENTICATION_CAPABILITIES, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::System::Wmi::{
    IEnumWbemClassObject, IWbemClassObject, IWbemContext, IWbemLocator, IWbemServices,
    WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_GENERIC_FLAG_TYPE, WBEM_INFINITE,
};
use windows::core::{BSTR, BOOL, GUID, PCWSTR};

use super::com::ComApartment;

/// CLSID_WbemLocator = {4590F811-1D3A-11D0-891F-00AA004B2E24}。
/// 注意与 IID_IWbemLocator={DC12A687-...} 不同，写错会 REGDB_E_CLASSNOTREG。
const CLSID_WBEM_LOCATOR: GUID = GUID::from_u128(0x4590f811_1d3a_11d0_891f_00aa004b2e24);
const RPC_C_AUTHN_WINNT: u32 = 10;
const RPC_C_AUTHZ_NONE: u32 = 0;

#[derive(Clone, Copy, Debug, Default)]
pub struct BrightnessState {
    /// 0 ~ 100
    pub percent: u8,
    pub available: bool,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn not_found() -> windows::core::Error {
    windows::core::Error::from_hresult(windows::core::HRESULT(0x80041001u32 as i32))
}

/// 打开 root\wmi 命名空间；调用方需已进入 COM 单元。
fn wmi_connect() -> windows::core::Result<IWbemServices> {
    let locator: IWbemLocator = unsafe { CoCreateInstance(&CLSID_WBEM_LOCATOR, None, CLSCTX_ALL) }?;
    let services = unsafe {
        locator.ConnectServer(
            &BSTR::from("root\\wmi"),
            &BSTR::default(),
            &BSTR::default(),
            &BSTR::default(),
            0,
            &BSTR::default(),
            None::<&IWbemContext>,
        )
    }?;
    unsafe {
        CoSetProxyBlanket(
            &services,
            RPC_C_AUTHN_WINNT,
            RPC_C_AUTHZ_NONE,
            PCWSTR::null(),
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOLE_AUTHENTICATION_CAPABILITIES::default(),
        )
    }?;
    Ok(services)
}

/// 查询内屏当前亮度百分比。
fn wmi_get() -> windows::core::Result<u8> {
    let services = wmi_connect()?;
    let query = BSTR::from("SELECT CurrentBrightness FROM WmiMonitorBrightness");
    let language = BSTR::from("WQL");
    let flags = WBEM_GENERIC_FLAG_TYPE(WBEM_FLAG_FORWARD_ONLY.0 | WBEM_FLAG_RETURN_IMMEDIATELY.0);
    let enumerator: IEnumWbemClassObject =
        unsafe { services.ExecQuery(&language, &query, flags, None::<&IWbemContext>) }?;
    let mut objects = [None::<IWbemClassObject>];
    let mut returned = 0u32;
    unsafe { enumerator.Next(WBEM_INFINITE, &mut objects, &mut returned) }.ok()?;
    if returned == 0 {
        return Err(not_found());
    }
    let object = objects[0].as_ref().ok_or_else(not_found)?;
    let name = wide("CurrentBrightness");
    let mut value = VARIANT::default();
    unsafe { object.Get(PCWSTR(name.as_ptr()), 0, &mut value, None, None) }?;
    let percent = i32::try_from(&value).unwrap_or(0).clamp(0, 100) as u8;
    Ok(percent)
}

/// 设置内屏亮度百分比（WmiSetBrightness(Timeout=0, Brightness=u8)）。
///
/// 关键点：`WmiSetBrightness` 的方法**定义**在类上（`GetMethod` 必须查类，
/// 查实例会返回 `0x8004101E WBEM_E_ILLEGAL_OPERATION`），但**调用**必须用
/// **实例**的 `__PATH`；拿类路径去 `ExecMethod` 会返回 `0x80041005 WBEM_E_UNEXPECTED`。
fn wmi_set(percent: u8) -> windows::core::Result<()> {
    let services = wmi_connect()?;

    let class_name = BSTR::from("WmiMonitorBrightnessMethods");
    let mut class = None::<IWbemClassObject>;
    unsafe {
        services.GetObject(
            &class_name,
            WBEM_GENERIC_FLAG_TYPE(0),
            None::<&IWbemContext>,
            Some(&mut class),
            None,
        )
    }?;
    let class = class.ok_or_else(not_found)?;

    let method = wide("WmiSetBrightness");
    let mut in_signature = None::<IWbemClassObject>;
    unsafe {
        class.GetMethod(
            PCWSTR(method.as_ptr()),
            0,
            &mut in_signature as *mut _,
            ptr::null_mut(),
        )
    }?;
    let in_signature = in_signature.ok_or_else(not_found)?;
    let in_params = unsafe { in_signature.SpawnInstance(0) }?;
    let timeout_name = wide("Timeout");
    let brightness_name = wide("Brightness");
    // Timeout 用 VT_I4：WMI 的 uint32 入参在 VARIANT 里按 i32 传递，
    // 传 VT_UI4/VT_UI8 会在 Put 阶段就返回 0x80041005。
    let timeout = VARIANT::from(0i32);
    let brightness = VARIANT::from(percent);
    unsafe {
        in_params.Put(PCWSTR(timeout_name.as_ptr()), 0, &timeout, 0)?;
        in_params.Put(PCWSTR(brightness_name.as_ptr()), 0, &brightness, 0)?;
    }

    // 枚举实例：多屏笔记本每块内屏一条，逐条写入，至少成功一条即算可用。
    let language = BSTR::from("WQL");
    let query = BSTR::from("SELECT * FROM WmiMonitorBrightnessMethods");
    let flags = WBEM_GENERIC_FLAG_TYPE(WBEM_FLAG_FORWARD_ONLY.0 | WBEM_FLAG_RETURN_IMMEDIATELY.0);
    let enumerator: IEnumWbemClassObject =
        unsafe { services.ExecQuery(&language, &query, flags, None::<&IWbemContext>) }?;
    let mut objects = [const { None::<IWbemClassObject> }; 8];
    let mut returned = 0u32;
    unsafe { enumerator.Next(WBEM_INFINITE, &mut objects, &mut returned) }.ok()?;
    if returned == 0 {
        return Err(not_found());
    }

    let path_name = wide("__PATH");
    let return_name = wide("ReturnValue");
    let method_name = BSTR::from("WmiSetBrightness");
    let mut written = false;
    for object in objects.iter().take(returned as usize).flatten() {
        let mut path_variant = VARIANT::default();
        if unsafe { object.Get(PCWSTR(path_name.as_ptr()), 0, &mut path_variant, None, None) }.is_err() {
            continue;
        }
        let Ok(path) = BSTR::try_from(&path_variant) else { continue };
        let mut out_params = None::<IWbemClassObject>;
        let result = unsafe {
            services.ExecMethod(
                &path,
                &method_name,
                WBEM_GENERIC_FLAG_TYPE(0),
                None::<&IWbemContext>,
                &in_params,
                Some(&mut out_params),
                None,
            )
        };
        if result.is_err() {
            continue;
        }
        // 驱动可能「调用成功但返回非 0」，例如不支持/被电源策略拒绝。
        if let Some(out) = out_params.as_ref() {
            let mut value = VARIANT::default();
            if unsafe { out.Get(PCWSTR(return_name.as_ptr()), 0, &mut value, None, None) }.is_ok() {
                if i32::try_from(&value).unwrap_or(0) != 0 {
                    continue;
                }
            }
        }
        written = true;
    }

    if written {
        Ok(())
    } else {
        Err(windows::core::Error::from_hresult(windows::core::HRESULT(0x80041005u32 as i32)))
    }
}

/// DDC/CI 回调共享数据。
struct DdcVisit {
    /// 写模式目标百分比；None 表示读模式。
    target: Option<u8>,
    /// 读到的亮度百分比（读模式）。
    percent: Option<u8>,
    /// 写模式是否至少成功写入一块物理屏。
    written: bool,
}

/// 枚举系统显示器，对第一块支持 DDC/CI 的物理屏执行读或写。
unsafe extern "system" fn visit_ddc(
    hmonitor: HMONITOR,
    _hdc: HDC,
    _clip: *mut windows::Win32::Foundation::RECT,
    data: LPARAM,
) -> BOOL {
    let visit = &mut *(data.0 as *mut DdcVisit);
    let mut count = 0u32;
    if GetNumberOfPhysicalMonitorsFromHMONITOR(hmonitor, &mut count).is_err() || count == 0 {
        return BOOL(1);
    }
    let mut physical = vec![PHYSICAL_MONITOR::default(); count as usize];
    if GetPhysicalMonitorsFromHMONITOR(hmonitor, &mut physical).is_err() {
        return BOOL(1);
    }
    for monitor in &physical {
        let handle = monitor.hPhysicalMonitor;
        let mut min = 0u32;
        let mut current = 0u32;
        let mut max = 0u32;
        if GetMonitorBrightness(handle, &mut min, &mut current, &mut max) == 0 || max <= min {
            continue;
        }
        match visit.target {
            None => {
                let pct = ((current - min) as f32 / (max - min) as f32 * 100.0).round() as u8;
                visit.percent = Some(pct.clamp(0, 100));
            }
            Some(target) => {
                let value = min + ((max - min) * target as u32) / 100;
                if SetMonitorBrightness(handle, value) != 0 {
                    visit.written = true;
                }
            }
        }
        if visit.percent.is_some() || visit.written {
            break;
        }
    }
    let _ = DestroyPhysicalMonitors(&physical);
    if visit.percent.is_some() || visit.written { BOOL(0) } else { BOOL(1) }
}

/// 用 DDC/CI 读取外接屏亮度百分比。
fn ddc_get() -> Option<u8> {
    let mut visit = DdcVisit { target: None, percent: None, written: false };
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(visit_ddc), LPARAM(&mut visit as *mut _ as isize));
    }
    visit.percent
}

/// 用 DDC/CI 设置外接屏亮度百分比。
fn ddc_set(percent: u8) -> bool {
    let mut visit = DdcVisit { target: Some(percent), percent: None, written: false };
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(visit_ddc), LPARAM(&mut visit as *mut _ as isize));
    }
    visit.written
}

pub fn get_brightness() -> BrightnessState {
    // 内屏优先；桌面机没有 WMI 亮度类时回退 DDC/CI。
    let _apartment = ComApartment::enter();
    if let Ok(percent) = wmi_get() {
        return BrightnessState { percent, available: true };
    }
    match ddc_get() {
        Some(percent) => BrightnessState { percent, available: true },
        None => BrightnessState::default(),
    }
}

/// 写入亮度；返回是否至少有一个显示设备成功接受。
pub fn set_brightness(percent: u8) -> bool {
    let percent = percent.clamp(0, 100);
    let _apartment = ComApartment::enter();
    if wmi_set(percent).is_ok() {
        return true;
    }
    ddc_set(percent)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 手动诊断：确认 WMI 内屏亮度可读（CLSID 写错会 REGDB_E_CLASSNOTREG）。
    #[test]
    #[ignore = "需要真实 Windows 桌面环境"]
    fn probe_brightness_sources() {
        let _apartment = ComApartment::enter();
        assert!(wmi_connect().is_ok(), "WbemLocator CLSID 应已注册");
        let percent = wmi_get().expect("WmiMonitorBrightness 应可读");
        assert!((0..=100).contains(&percent));
    }

    /// 手动诊断：写入一个邻近值再恢复，验证写入链路（会短暂改变画面亮度）。
    #[test]
    #[ignore = "需要真实 Windows 桌面环境"]
    fn probe_brightness_write() {
        let state = get_brightness();
        println!("before={state:?}");
        if !state.available {
            println!("亮度不可用，跳过");
            return;
        }
        // 模拟面板：写入发生在 spawn_blocking 的池化线程上，未必初始化过 COM。
        let (ok, target, after) = std::thread::spawn(move || {
            let target = if state.percent > 20 { state.percent - 5 } else { state.percent + 5 };
            let ok = set_brightness(target);
            (ok, target, get_brightness())
        })
        .join()
        .expect("诊断线程不应 panic");
        println!("fresh_thread: set_brightness({target})={ok} after={after:?}");
        let restored = set_brightness(state.percent);
        println!("restore({}) -> {} now={:?}", state.percent, restored, get_brightness());
    }
}
