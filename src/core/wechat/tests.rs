//! 快照文件层的离屏自测：不动真实微信目录，全在临时目录里跑。

use std::path::{Path, PathBuf};

use super::launch::launch_id_from_args;
use super::profile::{is_safe_id, list_profiles};
use super::settings::WeChatSettings;
use super::{backup, restore, AVATAR_FILE};

struct Fixture {
    root: PathBuf,
    settings: WeChatSettings,
}

impl Fixture {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!("astrabar-wechat-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let data = root.join("wechat_data");
        let config = data.join("all_users").join("config");
        let heads = data.join("all_users").join("head_imgs").join("0");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::create_dir_all(&heads).unwrap();
        let settings = WeChatSettings {
            data_dir: data.to_string_lossy().to_string(),
            install_dir: String::new(),
            exe_name: "Weixin.exe".into(),
            profiles_dir: root.join("wechat_accounts"),
        };
        Self { root, settings }
    }

    fn config(&self) -> PathBuf {
        self.settings.config_dir()
    }

    fn heads(&self) -> PathBuf {
        self.settings.head_dir()
    }

    /// 写一套凭据 + 当前账号头像。
    fn login_as(&self, id: &str, credential: &str) {
        for name in super::CREDENTIAL_FILES {
            std::fs::write(self.config().join(name), format!("{credential}:{name}")).unwrap();
        }
        for entry in std::fs::read_dir(self.heads()).unwrap().filter_map(Result::ok) {
            let _ = std::fs::remove_file(entry.path());
        }
        std::fs::write(self.heads().join(id), avatar_bytes()).unwrap();
    }

    fn credential(&self, name: &str) -> String {
        std::fs::read_to_string(self.config().join(name)).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// 一小段合法的 JPEG 头 + 任意尾巴；解码在离屏单测里不跑（只测文件搬运）。
fn avatar_bytes() -> &'static [u8] {
    b"\xFF\xD8\xFF\xE0\x00\x10JFIF\x00\x01\x01\x00\x00\x01\x00\x01\x00\x00\xFF\xD9"
}

fn only_file(dir: &Path) -> String {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    names.join(",")
}

#[test]
fn backup_then_restore_writes_credentials_and_avatar_back() {
    let fx = Fixture::new("roundtrip");
    fx.login_as("10001", "account-one");

    let result = backup("测试号", &fx.settings);
    assert!(result.ok, "{}", result.text());

    let profiles = list_profiles(&fx.settings.profiles_dir);
    assert_eq!(profiles.len(), 1);
    assert_eq!(profiles[0].id, "10001");
    assert_eq!(profiles[0].nickname, "测试号");
    assert_eq!(profiles[0].avatar_file.as_deref(), Some(AVATAR_FILE));
    assert_eq!(profiles[0].file_count, 5);

    // 换一套凭据，再从快照切回去。
    fx.login_as("20002", "account-two");
    assert!(fx.credential("global_config").starts_with("account-two"));

    let result = restore("10001", &fx.settings, false);
    assert!(result.ok, "{}", result.text());
    assert!(fx.credential("global_config").starts_with("account-one"));
    // 换账号时旧头像必须清掉，只留下快照账号 ID 的那一个。
    assert_eq!(only_file(&fx.heads()), "10001");
}

#[test]
fn backup_same_account_overwrites_instead_of_accumulating() {
    let fx = Fixture::new("overwrite");
    fx.login_as("10001", "v1");
    assert!(backup("一号", &fx.settings).ok);
    fx.login_as("10001", "v2");
    assert!(backup("一号改", &fx.settings).ok);

    let profiles = list_profiles(&fx.settings.profiles_dir);
    assert_eq!(profiles.len(), 1);
    assert_eq!(profiles[0].nickname, "一号改");
    assert!(std::fs::read_to_string(profiles[0].dir.join("global_config"))
        .unwrap()
        .starts_with("v2"));
}

#[test]
fn backup_requires_login_state() {
    let fx = Fixture::new("empty");
    std::fs::write(fx.config().join("global_config"), "cred").unwrap();
    // head_imgs 空 → 没有当前登录账号。
    let result = backup("空号", &fx.settings);
    assert!(!result.ok);
    assert!(result.message.contains("head_imgs"));
}

#[test]
fn snapshot_id_must_not_escape_directory() {
    assert!(is_safe_id("10001"));
    assert!(!is_safe_id(""));
    assert!(!is_safe_id(".."));
    assert!(!is_safe_id("a..b"));
    assert!(!is_safe_id(".hidden"));
    assert!(!is_safe_id("a/b"));
    assert!(!is_safe_id("a\\b"));
    assert!(!is_safe_id("c:"));
}


#[test]
fn launch_arguments_accept_both_forms_and_old_alias() {
    fn args(items: &[&str]) -> std::vec::IntoIter<String> {
        items.iter().map(|s| s.to_string()).collect::<Vec<_>>().into_iter()
    }
    assert_eq!(
        launch_id_from_args(args(&["astrabar.exe", "--wechat-launch", "10001"])).as_deref(),
        Some("10001")
    );
    assert_eq!(launch_id_from_args(args(&["--wechat-launch=10002"])).as_deref(), Some("10002"));
    // 早期别名仍要兼容（旧快捷方式）。
    assert_eq!(launch_id_from_args(args(&["--wechat-login", "\"10003\""])).as_deref(), Some("10003"));
    assert_eq!(launch_id_from_args(args(&["--other"])), None);
}


/// GDI+ 实际解码路径（需要 assets 里的真实图片）。
/// 跑法：`cargo test --lib avatar_gdiplus_roundtrip -- --ignored`
#[test]
#[ignore]
fn avatar_gdiplus_roundtrip() {
    let png = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join("astrabar.png");
    let pixels = super::avatar::load_pixels(&png, 128).expect("头像应能解码");
    assert_eq!(pixels.width, 128);
    assert_eq!(pixels.height, 128);
    assert_eq!(pixels.rgba.len(), 128 * 128 * 4);

    let ico = std::env::temp_dir().join(format!("astrabar-ico-{}.ico", std::process::id()));
    super::avatar::write_ico(&png, &ico).expect("应能生成 ico");
    let bytes = std::fs::read(&ico).unwrap();
    assert_eq!(&bytes[..4], &[0, 0, 1, 0]);
    assert_eq!(u16::from_le_bytes([bytes[4], bytes[5]]), 1);
    // PNG-in-ICO：数据区以 PNG 魔数开头。
    assert_eq!(&bytes[22..26], &[0x89, b'P', b'N', b'G']);
    let _ = std::fs::remove_file(&ico);
}
