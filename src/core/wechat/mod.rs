//! 微信登录态快照（UI 无关）。
//!
//! 微信 4.x 的当前账号由 `all_users\config` 下 4 个文件决定，
//! `all_users\head_imgs\0` 里以账号数字 ID 命名的文件就是当前账号头像。
//! 把这组文件存成快照，切换时写回去再启动微信即可免扫码登录；
//! 微信握着写句柄但不握改名，所以运行中实例不受替换影响，可以多开共存。
//!
//! 这里只做文件与进程操作，不碰任何界面：
//! - 设置页：备份 / 列表 / 切换 / 删除 / 清理 / 快捷方式
//! - 主程序：`--wechat-launch <账号ID>` 命令行入口
//! - Dock：按进程 PID 取快照头像当图标

pub mod avatar;
mod journal;
pub mod launch;
pub mod profile;
mod settings;
mod shortcut;
mod snapshot;
#[cfg(test)]
mod tests;

pub use launch::launch_id_from_args;
pub use profile::{list_profiles, WeChatProfile};
pub use settings::{inspect, WeChatSettings, WeChatStatus};
pub use shortcut::create_desktop_shortcut;
pub use snapshot::{backup, cleanup, delete, restore, WeChatResult};

/// 4 个凭据文件（相对 all_users\config）。旧版客户端可能没有 client_config 两个。
pub const CREDENTIAL_FILES: [&str; 4] =
    ["global_config", "global_config.crc", "client_config", "client_config.crc"];

/// 快照目录名：账号数字 ID。
pub const AVATAR_FILE: &str = "avatar.jpg";
