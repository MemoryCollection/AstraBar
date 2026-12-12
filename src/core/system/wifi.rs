//! Wi-Fi 扫描/连接：Native WiFi API（wlanapi.dll）。
//! 与 Orbit-C# WifiService 同一路径；profile XML 用 hex SSID 兼容中文网络名。

use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::WiFi::{
    wlan_connection_mode_profile, wlan_interface_state_connected, WlanCloseHandle, WlanConnect,
    WlanDisconnect, WlanEnumInterfaces, WlanFreeMemory, WlanGetAvailableNetworkList, WlanOpenHandle,
    WlanScan, WlanSetProfile, DOT11_SSID, WLAN_AVAILABLE_NETWORK, WLAN_AVAILABLE_NETWORK_CONNECTED,
    WLAN_AVAILABLE_NETWORK_HAS_PROFILE, WLAN_CONNECTION_PARAMETERS, WLAN_INTERFACE_INFO_LIST,
};
use windows::core::PCWSTR;

const WLAN_CLIENT_VERSION: u32 = 2;
const DOT11_BSS_TYPE_INFRASTRUCTURE: i32 = 1;

#[derive(Clone, Debug)]
pub struct WifiNetwork {
    pub ssid: String,
    /// 0 ~ 100
    pub signal: u32,
    pub connected: bool,
    pub has_profile: bool,
    pub secured: bool,
}

#[derive(Clone, Debug, Default)]
pub struct WifiState {
    pub available: bool,
    pub connected_ssid: String,
    pub networks: Vec<WifiNetwork>,
    pub error: String,
}

/// WlanOpenHandle / WlanCloseHandle 配对。
struct ClientHandle(HANDLE);

impl Drop for ClientHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = WlanCloseHandle(self.0, None);
        }
    }
}

fn open_client() -> Result<ClientHandle, String> {
    let mut handle = HANDLE::default();
    let mut negotiated = 0u32;
    let rc = unsafe { WlanOpenHandle(WLAN_CLIENT_VERSION, None, &mut negotiated, &mut handle) };
    if rc != 0 {
        return Err(format!("WlanOpenHandle 失败：{rc}"));
    }
    Ok(ClientHandle(handle))
}

/// 取第一块可用无线网卡（优先已连接的）。
unsafe fn active_interface(client: HANDLE) -> Result<(windows::core::GUID, bool), String> {
    let mut list_ptr: *mut WLAN_INTERFACE_INFO_LIST = ptr::null_mut();
    let rc = WlanEnumInterfaces(client, None, &mut list_ptr);
    if rc != 0 || list_ptr.is_null() {
        return Err(format!("EnumInterfaces 失败：{rc}"));
    }
    let list = &*list_ptr;
    // WLAN_*_LIST 在 C 里是变长数组，windows-rs 只声明 [T; 1]；
    // 用 Rust 下标访问第 2 项会越界 panic，必须走原始指针偏移。
    let interfaces = std::ptr::addr_of!(list.InterfaceInfo) as *const windows::Win32::NetworkManagement::WiFi::WLAN_INTERFACE_INFO;
    let mut fallback = None;
    let mut connected = None;
    for i in 0..list.dwNumberOfItems as usize {
        let info = &*interfaces.add(i);
        // 必须先把 GUID 拷出来再 WlanFreeMemory：info 是指向 Wlan 分配内存的引用，
        // 先释放再读会拿到 heap 垃圾（表现为 WlanScan 稳定返回 1168）。
        if info.isState == wlan_interface_state_connected {
            connected = Some(info.InterfaceGuid);
            break;
        }
        if fallback.is_none() {
            fallback = Some(info.InterfaceGuid);
        }
    }
    WlanFreeMemory(list_ptr as *const c_void);
    connected
        .map(|g| (g, true))
        .or_else(|| fallback.map(|g| (g, false)))
        .ok_or_else(|| "未找到无线网卡".to_string())
}

fn ssid_bytes(network: &WLAN_AVAILABLE_NETWORK) -> &[u8] {
    let len = network.dot11Ssid.uSSIDLength as usize;
    let len = len.min(network.dot11Ssid.ucSSID.len());
    &network.dot11Ssid.ucSSID[..len]
}

fn decode_ssid(network: &WLAN_AVAILABLE_NETWORK) -> String {
    String::from_utf8_lossy(ssid_bytes(network)).trim_end_matches('\0').to_string()
}

/// 读取最近一次扫描结果；同名 SSID 去重（信号取最强，标志位取并集）。
/// 定时轮询走这里，不要每次都 WlanScan（频繁主动扫描会干扰连接）。
pub fn list() -> WifiState {
    let client = match open_client() {
        Ok(c) => c,
        Err(e) => return WifiState { error: e, ..Default::default() },
    };
    let (guid, _) = match unsafe { active_interface(client.0) } {
        Ok(v) => v,
        Err(e) => return WifiState { error: e, ..Default::default() },
    };
    let mut list_ptr: *mut windows::Win32::NetworkManagement::WiFi::WLAN_AVAILABLE_NETWORK_LIST =
        ptr::null_mut();
    let mut rc = unsafe { WlanGetAvailableNetworkList(client.0, &guid, 0, None, &mut list_ptr) };
    // 1168 = ERROR_NOT_FOUND：扫描缓存为空（刚开机/刚开面板）。
    // 这种情形主动触发一次扫描后重试，避免首屏「没有网络」；后续轮询只读缓存。
    if rc == 1168 {
        let _ = unsafe { WlanScan(client.0, &guid, None, None, None) };
        std::thread::sleep(std::time::Duration::from_millis(800));
        rc = unsafe { WlanGetAvailableNetworkList(client.0, &guid, 0, None, &mut list_ptr) };
    }
    if rc != 0 || list_ptr.is_null() {
        return WifiState {
            available: true,
            error: format!("GetAvailableNetworkList 失败：{rc}"),
            ..Default::default()
        };
    }

    let mut merged: HashMap<String, WifiNetwork> = HashMap::new();
    unsafe {
        let list = &*list_ptr;
        let networks = std::ptr::addr_of!(list.Network)
            as *const windows::Win32::NetworkManagement::WiFi::WLAN_AVAILABLE_NETWORK;
        for i in 0..list.dwNumberOfItems as usize {
            let net = &*networks.add(i);
            let ssid = decode_ssid(net);
            if ssid.is_empty() {
                continue;
            }
            let flags = net.dwFlags;
            let connected = flags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0;
            let has_profile = flags & WLAN_AVAILABLE_NETWORK_HAS_PROFILE != 0;
            let secured = net.bSecurityEnabled.as_bool();
            let signal = net.wlanSignalQuality.min(100);
            merged
                .entry(ssid.clone())
                .and_modify(|existing| {
                    existing.signal = existing.signal.max(signal);
                    existing.connected |= connected;
                    existing.has_profile |= has_profile;
                    existing.secured |= secured;
                })
                .or_insert(WifiNetwork { ssid, signal, connected, has_profile, secured });
        }
        WlanFreeMemory(list_ptr as *const c_void);
    }

    let mut networks: Vec<WifiNetwork> = merged.into_values().collect();
    networks.sort_by(|a, b| {
        b.connected.cmp(&a.connected)
            .then_with(|| b.signal.cmp(&a.signal))
            .then_with(|| a.ssid.cmp(&b.ssid))
    });
    let connected_ssid = networks.iter().find(|n| n.connected).map(|n| n.ssid.clone()).unwrap_or_default();
    WifiState { available: true, connected_ssid, networks, error: String::new() }
}

/// 主动触发一次扫描（点「刷新」时调用）；结果异步产生，由下一次 list() 读到。
pub fn scan() -> Result<(), String> {
    let client = open_client()?;
    let (guid, _) = unsafe { active_interface(client.0) }?;
    let rc = unsafe { WlanScan(client.0, &guid, None, None, None) };
    if rc != 0 {
        return Err(format!("触发扫描失败：{rc}"));
    }
    Ok(())
}

fn to_wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
        .replace('"', "&quot;").replace('\'', "&apos;")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

/// 生成 WPA2-PSK profile XML；开放网络不带 security 节点。
fn profile_xml(ssid: &str, raw_ssid: &[u8], password: Option<&str>) -> String {
    let name = xml_escape(ssid);
    let ssid_hex = hex(raw_ssid);
    let security = match password {
        Some(pwd) if !pwd.is_empty() => format!(
            "<MSM><security><authEncryption><authentication>WPA2PSK</authentication>\
             <encryption>AES</encryption><useOneX>false</useOneX></authEncryption>\
             <sharedKey><keyType>passPhrase</keyType><protected>false</protected>\
             <keyMaterial>{}</keyMaterial></sharedKey></security></MSM>",
            xml_escape(pwd)
        ),
        _ => String::new(),
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
         <WLANProfile xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v1\">\
         <name>{name}</name><SSIDConfig><SSID><hex>{ssid_hex}</hex></SSID></SSIDConfig>\
         <connectionType>ESS</connectionType><connectionMode>auto</connectionMode>\
         {security}</WLANProfile>"
    )
}

/// 连接网络；password 仅在需要新建 profile 时使用。
pub fn connect(ssid: &str, password: Option<&str>) -> Result<(), String> {
    let client = open_client()?;
    let (guid, _) = unsafe { active_interface(client.0) }?;

    // 从扫描结果拿原始 SSID 字节（hex profile 必须按真实字节写）。
    let mut raw_ssid: Vec<u8> = ssid.as_bytes().to_vec();
    let mut list_ptr: *mut windows::Win32::NetworkManagement::WiFi::WLAN_AVAILABLE_NETWORK_LIST =
        ptr::null_mut();
    if unsafe { WlanGetAvailableNetworkList(client.0, &guid, 0, None, &mut list_ptr) } == 0
        && !list_ptr.is_null()
    {
        unsafe {
            let list = &*list_ptr;
            let nets = std::ptr::addr_of!(list.Network)
                as *const windows::Win32::NetworkManagement::WiFi::WLAN_AVAILABLE_NETWORK;
            for i in 0..list.dwNumberOfItems as usize {
                let net = &*nets.add(i);
                if decode_ssid(net) == ssid {
                    raw_ssid = ssid_bytes(net).to_vec();
                    break;
                }
            }
            WlanFreeMemory(list_ptr as *const c_void);
        }
    }

    // 没有 profile 时按密码写入一个；已有同名 profile 直接覆盖更新。
    let needs_profile = password.is_some() || {
        let mut ptr: *mut windows::Win32::NetworkManagement::WiFi::WLAN_AVAILABLE_NETWORK_LIST = ptr::null_mut();
        let has = if unsafe { WlanGetAvailableNetworkList(client.0, &guid, 0, None, &mut ptr) } == 0 && !ptr.is_null() {
            let list = unsafe { &*ptr };
            let nets = std::ptr::addr_of!(list.Network)
                as *const windows::Win32::NetworkManagement::WiFi::WLAN_AVAILABLE_NETWORK;
            let found = (0..list.dwNumberOfItems as usize).any(|i| {
                let net = unsafe { &*nets.add(i) };
                decode_ssid(net) == ssid && net.dwFlags & WLAN_AVAILABLE_NETWORK_HAS_PROFILE != 0
            });
            unsafe { WlanFreeMemory(ptr as *const c_void) };
            found
        } else { false };
        !has
    };
    if needs_profile {
        let xml = profile_xml(ssid, &raw_ssid, password);
        let xml_wide = to_wide(&xml);
        let mut reason = 0u32;
        let rc = unsafe {
            WlanSetProfile(
                client.0,
                &guid,
                0,
                PCWSTR(xml_wide.as_ptr()),
                None,
                true,
                None,
                &mut reason,
            )
        };
        if rc != 0 {
            return Err(format!("写入 Wi-Fi 配置失败：{rc}（原因 {reason}）"));
        }
    }

    let ssid_wide = to_wide(ssid);
    let mut ssid_struct = DOT11_SSID::default();
    ssid_struct.uSSIDLength = raw_ssid.len().min(32) as u32;
    ssid_struct.ucSSID[..ssid_struct.uSSIDLength as usize].copy_from_slice(&raw_ssid[..ssid_struct.uSSIDLength as usize]);
    let params = WLAN_CONNECTION_PARAMETERS {
        wlanConnectionMode: wlan_connection_mode_profile,
        strProfile: PCWSTR(ssid_wide.as_ptr()),
        pDot11Ssid: &mut ssid_struct,
        pDesiredBssidList: ptr::null_mut(),
        dot11BssType: windows::Win32::NetworkManagement::WiFi::DOT11_BSS_TYPE(DOT11_BSS_TYPE_INFRASTRUCTURE),
        dwFlags: 0,
    };
    let rc = unsafe { WlanConnect(client.0, &guid, &params, None) };
    if rc != 0 {
        return Err(format!("连接失败：{rc}"));
    }
    Ok(())
}

pub fn disconnect() -> Result<(), String> {
    let client = open_client()?;
    let (guid, connected) = unsafe { active_interface(client.0) }?;
    if !connected {
        return Ok(());
    }
    let rc = unsafe { WlanDisconnect(client.0, &guid, None) };
    if rc != 0 {
        return Err(format!("断开失败：{rc}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_xml_uses_hex_ssid_and_escapes_password() {
        // 中文 SSID 走 hex，避免 profile 名称编码问题；密码里的 XML 特殊字符要转义。
        let ssid_bytes = "测试网络".as_bytes().to_vec();
        let xml = profile_xml("测试网络", &ssid_bytes, Some("a&b<c"));
        assert!(xml.contains(&hex(&ssid_bytes)));
        assert!(xml.contains("WPA2PSK"));
        assert!(xml.contains("a&amp;b&lt;c"));
        assert!(!xml.contains("a&b<c"));
    }

    #[test]
    fn open_network_has_no_security_block() {
        let xml = profile_xml("Guest", b"Guest", None);
        assert!(!xml.contains("<security>"));
        assert!(xml.contains("connectionMode"));
    }

    /// 手动诊断：确认扫描链路全通（曾因先释放内存再读 GUID 导致稳定 1168）。
    #[test]
    #[ignore = "需要真实无线网卡"]
    fn probe_native_wifi() {
        let client = open_client().expect("WlanOpenHandle 应成功");
        let (guid, connected) = unsafe { active_interface(client.0) }.expect("应有无线网卡");
        assert_ne!(guid, windows::core::GUID::zeroed());
        let mut list: *mut windows::Win32::NetworkManagement::WiFi::WLAN_AVAILABLE_NETWORK_LIST = ptr::null_mut();
        let before = unsafe { WlanGetAvailableNetworkList(client.0, &guid, 0, None, &mut list) };
        let scan = unsafe { WlanScan(client.0, &guid, None, None, None) };
        assert_eq!(before, 0, "扫描缓存应可用（connected={connected}）");
        assert_eq!(scan, 0, "WlanScan 应成功");
    }
}
