//! 星坞邮箱跨进程协议。
//! watch（常驻监听）/ mail-app（按需窗口）→ 主程序：loopback TCP，一行一条 JSON。

pub mod client;
pub mod model;
pub mod server;

pub use client::{post, post_app, post_watch};
pub use model::{
    base64url_decode, base64url_encode, open_arguments, unix_now, watch_status_view, AppMessage,
    Envelope, NoticePayload, WatchAccountStatus, WatchMessage, WatchStatusFile, IPC_ADDR, IPC_PORT,
    WATCH_HEARTBEAT_SECS, WATCH_STALE_SECS,
};
pub use server::{start as start_server, IpcStop};
