//! 客户端：watch / mail-app 用它把一条消息投给主程序。
//! 每次连接发一行就关，天然无状态；主程序没起来时短暂重试。

use std::io::Write;
use std::net::TcpStream;
use std::time::Duration;

use crate::mail_ipc::model::{Envelope, IPC_ADDR, IPC_PORT};

/// 投递一条消息。返回是否成功；失败由调用方决定是否缓存重发。
pub fn post(env: &Envelope) -> bool {
    let line = env.to_line();
    let addr = (IPC_ADDR, IPC_PORT);
    for _ in 0..3 {
        match TcpStream::connect(addr) {
            Ok(mut stream) => {
                let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                let ok = stream.write_all(line.as_bytes()).is_ok() && stream.flush().is_ok();
                if ok {
                    return true;
                }
            }
            Err(_) => std::thread::sleep(Duration::from_millis(150)),
        }
    }
    false
}

/// 便捷：发一条 watch 消息。
pub fn post_watch(msg: crate::mail_ipc::model::WatchMessage) -> bool {
    post(&Envelope::Watch(msg))
}

/// 便捷：发一条 mail-app 消息。
pub fn post_app(msg: crate::mail_ipc::model::AppMessage) -> bool {
    post(&Envelope::App(msg))
}
