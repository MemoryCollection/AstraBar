//! 服务端：主程序起一个后台线程，accept 连接、读一行消息、回调。
//! 每条消息一个短连接，读超时避免挂死；stop 置位后靠超时退出。

use std::io::{BufRead, BufReader};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crate::mail_ipc::model::{Envelope, IPC_ADDR, IPC_PORT};

/// 监听服务的停止句柄，交给主程序持有。
#[derive(Clone)]
pub struct IpcStop(Arc<AtomicBool>);

impl IpcStop {
    pub fn stop(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// 启动监听线程。返回一个停止句柄。
/// 端口被占用（主程序多开）时返回 Err，调用方据此放弃重复监听。
pub fn start<F: Fn(Envelope) + Send + 'static>(on_msg: F) -> Result<IpcStop, String> {
    let listener = TcpListener::bind((IPC_ADDR, IPC_PORT))
        .map_err(|e| format!("IPC 端口 {IPC_PORT} 绑定失败: {e}"))?;
    let _ = listener.set_nonblocking(true);
    let flag = Arc::new(AtomicBool::new(false));
    let stop = IpcStop(flag.clone());

    std::thread::Builder::new()
        .name("astrabar-mail-ipc".into())
        .spawn(move || loop {
            if flag.load(Ordering::Relaxed) {
                break;
            }
            match listener.accept() {
                Ok((stream, _)) => {
                    let cb = &on_msg;
                    handle_stream(stream, cb);
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(40));
                }
                Err(_) => break,
            }
        })
        .map_err(|e| e.to_string())?;

    Ok(stop)
}

fn handle_stream<F: Fn(Envelope)>(stream: TcpStream, on_msg: &F) {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    if reader.read_line(&mut line).is_ok() {
        if let Some(env) = Envelope::from_line(&line) {
            on_msg(env);
        }
    }
}
