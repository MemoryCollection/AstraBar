//! 星坞邮箱跨进程协议。
//! watch（常驻监听）/ mail-app（按需窗口）→ 主程序：loopback TCP，一行一条 JSON。

pub mod client;
pub mod model;
pub mod server;

pub use client::{post, post_app, post_watch};
pub use model::{
    base64url_decode, base64url_encode, open_arguments, AppMessage, Envelope, NoticePayload,
    WatchMessage, IPC_ADDR, IPC_PORT,
};
pub use server::{start as start_server, IpcStop};
