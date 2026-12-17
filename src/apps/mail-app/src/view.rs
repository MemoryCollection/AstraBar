//! Dioxus(WebView) 渲染：账号 + 历史列表 + 单封详情。
//! 数据只在窗口存活期间驻留；中文字体与折行交给 WebView2。

use dioxus::prelude::*;

use astrabar::mail_ipc::watch_status_view;
use astrabar_ui_style::titlebar::{minimize, toggle_maximize};

use crate::fetch::{mark_seen_remote, translate_text, MailStore, ReadSyncJob, TranslateJob};

const STYLE: &str = r#"
    * { box-sizing: border-box; }
    html, body { margin: 0; height: 100%; }
    body {
        font-family: "Microsoft YaHei", "Segoe UI", sans-serif;
        font-size: 14px; line-height: 1.6; color: var(--ab-text);
        background: var(--ab-frame); overflow: hidden;
    }
    .app { display: flex; flex-direction: column; height: 100vh; }
    .topbar {
        display: flex; align-items: center; gap: 16px; height: 46px;
        padding: 0 4px 0 18px; background: var(--ab-surface-alt); border-bottom: 1px solid var(--ab-line);
        flex: 0 0 auto; user-select: none;
    }
    /* 顶栏兼任自绘标题栏：按钮保持原生 caption 按钮的手感。 */
    .topbar .tb-btn {
        width: 40px; height: 100%; flex: 0 0 40px; border: 0; background: transparent;
        color: var(--ab-text-muted); cursor: default; font-size: 15px; line-height: 1;
        display: flex; align-items: center; justify-content: center;
    }
    .topbar .tb-btn:hover { background: var(--ab-surface-hover); color: var(--ab-text); }
    .topbar .tb-btn.close:hover { background: var(--ab-danger-hover); color: var(--ab-on-signal); }
    .brand { font-size: 16px; font-weight: 700; color: var(--ab-text); }
    .summary { color: var(--ab-text-muted); font-size: 12px; flex: 1; }
    .status { color: var(--ab-info-text); font-size: 12px; }
    .main { display: flex; flex: 1; min-height: 0; }
    .sidebar {
        width: 213px; flex: 0 0 213px; border-right: 1px solid var(--ab-line);
        display: flex; flex-direction: column; min-height: 0; background: var(--ab-surface-alt);
    }
    .section-title {
        padding: 12px 14px 6px; color: var(--ab-text-faint); font-size: 12px; letter-spacing: .5px;
    }
    .accounts { display: flex; gap: 6px; padding: 0 12px 8px; flex-wrap: wrap; }
    .account {
        background: var(--ab-surface-2); color: var(--ab-text-muted); border: 1px solid var(--ab-line);
        border-radius: 5px; padding: 4px 10px; font-size: 12px; cursor: pointer;
    }
    .account.active { background: var(--ab-signal-soft); color: var(--ab-unread-fg); border-color: var(--ab-signal-line); }
    .account-line { display: flex; flex-direction: column; align-items: flex-start; }
    .watch-text { color: var(--ab-text-muted); font-size: 11px; margin-top: 2px; }
    .watch-dot {
        display: inline-block; width: 7px; height: 7px; border-radius: 50%;
        margin-right: 5px; vertical-align: middle;
    }
    .watch-dot.ok { background: var(--ab-success); }
    .watch-dot.warn { background: var(--ab-warning); }
    .watch-dot.fail { background: var(--ab-danger); }
    .watch-dot.dim { background: var(--ab-status-dim); }
    .top-watch { display: flex; align-items: center; gap: 4px; }
    .list { flex: 1; overflow-y: auto; padding: 0 8px 8px; }
    .mail-item {
        display: block; width: 100%; text-align: left; background: transparent;
        border: 0; border-radius: 6px; padding: 10px; margin-bottom: 4px;
        color: inherit; cursor: pointer; border-left: 3px solid transparent;
    }
    .mail-item:hover { background: var(--ab-surface-2); }
    .mail-item.active { background: var(--ab-surface-2); border-left-color: var(--ab-signal-text); }
    .mail-top { display: flex; justify-content: space-between; gap: 8px; }
    .sender { font-weight: 600; color: var(--ab-text); font-size: 12px; }
    .time { color: var(--ab-text-subtle); font-size: 11px; flex: 0 0 auto; }
    .subject {
        color: var(--ab-text); font-size: 12px; margin-top: 2px;
        overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
    }
    .preview {
        color: var(--ab-text-faint); font-size: 11px; margin-top: 2px;
        overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
    }
    .badge {
        display: inline-block; margin-right: 6px; padding: 0 5px;
        border-radius: 3px; font-size: 11px; line-height: 17px;
    }
    .badge.unread { background: var(--ab-unread-bg); color: var(--ab-unread-fg); }
    .badge.code { background: var(--ab-code-bg); color: var(--ab-code-fg); }
    .more {
        margin: 4px 12px 12px; padding: 7px; background: var(--ab-surface);
        border: 1px solid var(--ab-line); border-radius: 5px; color: var(--ab-text-muted); cursor: pointer;
    }
    .more:hover { background: var(--ab-surface-hover); }
    .more:disabled { opacity: .45; cursor: default; }
    /* 深色滚动条：列表与详情统一管理，避免 WebView2 默认浅色条破坏配色。 */
    .list, .detail { scrollbar-width: thin; scrollbar-color: var(--ab-scroll-thumb) transparent; }
    .list::-webkit-scrollbar, .detail::-webkit-scrollbar { width: 10px; }
    .list::-webkit-scrollbar-track, .detail::-webkit-scrollbar-track {
        background: transparent;
    }
    .list::-webkit-scrollbar-thumb, .detail::-webkit-scrollbar-thumb {
        background: var(--ab-scroll-thumb); border: 2px solid transparent; border-radius: 8px;
        background-clip: padding-box;
    }
    .list::-webkit-scrollbar-thumb:hover, .detail::-webkit-scrollbar-thumb:hover {
        background: var(--ab-scroll-thumb-hover); border: 2px solid transparent; border-radius: 8px;
        background-clip: padding-box;
    }
    .filter-row { display: flex; gap: 6px; padding: 0 12px 8px; }
    .filter-btn {
        flex: 1; padding: 5px 0; text-align: center; font-size: 12px;
        background: var(--ab-surface); color: var(--ab-text-muted); border: 1px solid var(--ab-line);
        border-radius: 5px; cursor: pointer;
    }
    .filter-btn.active { background: var(--ab-signal-soft); color: var(--ab-unread-fg); border-color: var(--ab-signal-line); }
    .detail { flex: 1; min-width: 0; overflow-y: auto; padding: 24px 28px; }
    .detail h1 { font-size: 20px; margin: 0 0 10px; color: var(--ab-text); word-break: break-all; }
    .meta { color: var(--ab-text-muted); font-size: 13px; margin-bottom: 3px; word-break: break-all; }
    .label { color: var(--ab-text-faint); margin-right: 6px; }
    .divider { border: 0; border-top: 1px solid var(--ab-line); margin: 16px 0; }
    .toolbar { display: flex; gap: 8px; flex-wrap: wrap; margin: 12px 0; }
    .action {
        background: var(--ab-surface-2); color: var(--ab-text); border: 1px solid var(--ab-line);
        border-radius: 5px; padding: 6px 12px; cursor: pointer; font-size: 13px;
    }
    .action:hover { background: var(--ab-surface-hover); }
    .code-box {
        display: flex; align-items: center; gap: 14px; margin: 14px 0;
        padding: 14px 16px; border: 1px dashed var(--ab-code-box-line); border-radius: 8px;
        background: var(--ab-code-box-bg);
    }
    .code-number { color: var(--ab-code-number); font-size: 28px; font-weight: 700; letter-spacing: 2px; }
    .code-note { color: var(--ab-code-note); font-size: 12px; }
    .body { white-space: pre-wrap; word-break: break-word; color: var(--ab-text); }
    .hint { color: var(--ab-text-subtle); font-size: 12px; margin: 4px 0 10px; }
    .error { color: var(--ab-danger-text); font-size: 15px; padding: 30px; }
    .empty { color: var(--ab-text-faint); padding: 60px 10px; text-align: center; }
    .list-empty { color: var(--ab-text-faint); padding: 24px 10px; text-align: center; font-size: 12px; }
"#;

/// 翻译同样丢阻塞线程池：长邮件按块请求，UI 线程只显示「翻译中…」并接收结果。
fn spawn_translate(mut store: Signal<MailStore>, job: TranslateJob) {
    let to = job.to.clone();
    spawn(async move {
        let result = tokio::task::spawn_blocking(move || translate_text(job))
            .await
            .unwrap_or_else(|e| Err(format!("翻译任务中断：{e}")));
        store.write().finish_translate(&to, result);
    });
}

/// IMAP 回写放到阻塞线程池；Signal 只在 Dioxus 的 UI 任务里写，避免跨线程信号。
fn spawn_read_sync(mut store: Signal<MailStore>, job: ReadSyncJob) {
    spawn(async move {
        let uid = job.uid;
        let result = tokio::task::spawn_blocking(move || mark_seen_remote(&job.account, uid, true))
            .await
            .unwrap_or_else(|e| Err(format!("同步任务中断：{e}")));
        store.write().finish_read_sync(uid, result);
    });
}

pub fn app() -> Element {
    let initial = use_context::<MailStore>();
    let mut store = use_signal(|| initial);
    // 启动时定位到的邮件也要异步同步；只挂一次。
    use_hook(|| {
        let job = store.write().pending_sync.take();
        if let Some(job) = job {
            spawn_read_sync(store, job);
        }
        // 监听状态由 watch 进程的心跳文件驱动；窗口开着时定时重读。
        let mut poller = store;
        spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                poller.write().refresh_watch_status();
            }
        });
    });
    let state = store.read();
    // 译文直接占正文位置；按钮在「翻译 / 查看原文 / 查看译文」间切换。
    let show_translation = state.show_translation && !state.translated.is_empty();
    let body_text = if show_translation {
        state.translated.clone()
    } else {
        state.selected().map(|m| m.body.clone()).unwrap_or_default()
    };
    let translate_label = if state.translate_status == "翻译中…" {
        "翻译中…".to_string()
    } else if state.translated.is_empty() {
        "翻译邮件".to_string()
    } else if state.show_translation {
        "查看原文".to_string()
    } else {
        "查看译文".to_string()
    };
    let copy_note = if state.copy_status.is_empty() {
        "验证码 · 自动抽取".to_string()
    } else {
        format!("验证码 · {}", state.copy_status)
    };
    let (watch_class, watch_text) = watch_status_view(&state.watch_status, &state.account_id, true);
    let account_rows: Vec<(String, String, &'static str, String)> = state
        .accounts
        .iter()
        .map(|account| {
            let (class, text) = watch_status_view(&state.watch_status, &account.id, true);
            (account.id.clone(), account.display_name(), class, text)
        })
        .collect();
    let light = astrabar::core::color_mode::load_is_light();
    let css = astrabar_ui_style::with_local_mode(STYLE, light);

    rsx! {
        style { {css} }
        div { class: "app",
            header {
                class: "topbar",
                // 顶栏兼任自绘标题栏：整条可拖动、双击最大化/还原；
                // 按钮单独停掉冒泡，避免误拖动或误最大化。
                onmousedown: move |_| dioxus::desktop::window().drag(),
                ondoubleclick: move |_| toggle_maximize(),
                span { class: "brand", "邮箱" }
                span {
                    class: "summary",
                    "{state.accounts.len()} 个账号 · 最近 {state.days} 天 {state.visible_messages().count()}/{state.messages.len()} 封 · {state.unread_count()} 未读"
                }
                span { class: "top-watch",
                    i { class: "watch-dot {watch_class}" }
                    span { class: "status", "监听：{watch_text}" }
                }
                if !state.status.is_empty() {
                    span { class: "status", "{state.status}" }
                }
                button {
                    class: "tb-btn", title: "最小化",
                    onmousedown: move |e| e.stop_propagation(),
                    ondoubleclick: move |e| e.stop_propagation(),
                    onclick: move |_| minimize(),
                    "─"
                }
                button {
                    class: "tb-btn close", title: "关闭",
                    onmousedown: move |e| e.stop_propagation(),
                    ondoubleclick: move |e| e.stop_propagation(),
                    onclick: move |_| dioxus::desktop::window().close(),
                    "×"
                }
            }
            if !state.ok() {
                div { class: "error", "{state.error}" }
            } else {
                div { class: "main",
                    aside { class: "sidebar",
                        div { class: "section-title", "账号" }
                        div { class: "accounts",
                            for (id, name, dot, text) in account_rows.iter() {
                                button {
                                    class: if *id == state.account_id { "account active" } else { "account" },
                                    onclick: {
                                        let id = id.clone();
                                        move |_| store.write().switch_account(id.clone())
                                    },
                                    div { class: "account-line",
                                        span { "{name}" }
                                        span { class: "watch-text",
                                            i { class: "watch-dot {dot}" }
                                            "{text}"
                                        }
                                    }
                                }
                            }
                        }
                        div { class: "section-title", "邮件 · 最近 {state.days} 天" }
                        div { class: "filter-row",
                            button {
                                class: if state.unread_only { "filter-btn" } else { "filter-btn active" },
                                onclick: move |_| {
                                    let mut s = store.write();
                                    if s.unread_only { s.toggle_unread_filter() }
                                },
                                "全部"
                            }
                            button {
                                class: if state.unread_only { "filter-btn active" } else { "filter-btn" },
                                onclick: move |_| {
                                    let mut s = store.write();
                                    if !s.unread_only { s.toggle_unread_filter() }
                                },
                                "仅未读"
                            }
                        }
                        div { class: "list",
                            for mail in state.visible_messages() {
                                button {
                                    class: if Some(mail.uid) == state.selected_uid { "mail-item active" } else { "mail-item" },
                                    onclick: {
                                        let uid = mail.uid;
                                        move |_| {
                                            // 先切邮件 + 清本地未读，再取任务丢后台，点击不等网络。
                                            let job = {
                                                let mut s = store.write();
                                                s.open_message(uid);
                                                s.pending_sync.take()
                                            };
                                            if let Some(job) = job {
                                                spawn_read_sync(store, job);
                                            }
                                        }
                                    },
                                    div { class: "mail-top",
                                        span { class: "sender", "{mail.sender()}" }
                                        span { class: "time", "{mail.date}" }
                                    }
                                    div { class: "subject", "{mail.subject}" }
                                    div { class: "preview", "{mail.summary()}" }
                                    if mail.unread {
                                        span { class: "badge unread", "未读" }
                                    }
                                    if mail.code.is_some() {
                                        span { class: "badge code", "验证码" }
                                    }
                                }
                            }
                            if state.visible_messages().count() == 0 {
                                div { class: "list-empty", "没有符合条件的邮件" }
                            }
                        }
                        if state.days < 30 {
                            button { class: "more", onclick: move |_| store.write().load_more(), "加载更多历史" }
                        } else {
                            button { class: "more", disabled: true, "已加载 30 天" }
                        }
                    }
                    section { class: "detail",
                        if let Some(mail) = state.selected() {
                            h1 { "{mail.subject}" }
                            div { class: "meta", span { class: "label", "发件人：" } "{mail.sender()}" }
                            div { class: "meta", span { class: "label", "时间：" } "{mail.date}" }
                            div { class: "toolbar",
                                button {
                                    class: "action",
                                    onclick: {
                                        let uid = mail.uid;
                                        move |_| store.write().set_read_state(uid, false)
                                    },
                                    "标为未读"
                                }
                                button {
                                    class: "action",
                                    onclick: {
                                        let uid = mail.uid;
                                        move |_| store.write().set_read_state(uid, true)
                                    },
                                    "标为已读"
                                }
                                button {
                                    class: "action",
                                    onclick: move |_| {
                                        let mut s = store.write();
                                        if !s.translated.is_empty() {
                                            s.toggle_translation_view();
                                        } else {
                                            s.translate_selected();
                                            let job = s.pending_translate.take();
                                            drop(s);
                                            if let Some(job) = job {
                                                spawn_translate(store, job);
                                            }
                                        }
                                    },
                                    "{translate_label}"
                                }
                            }
                            if !state.translate_status.is_empty() {
                                div { class: "hint", "{state.translate_status}" }
                            }
                            hr { class: "divider" }
                            if let Some(code) = &mail.code {
                                div { class: "code-box",
                                    span { class: "code-number", "{code}" }
                                    span { class: "code-note", "{copy_note}" }
                                    button {
                                        class: "action",
                                        onclick: {
                                            let code = code.clone();
                                            move |_| store.write().copy_code(&code)
                                        },
                                        "复制验证码"
                                    }
                                }
                            }
                            div { class: "body", "{body_text}" }
                        } else {
                            div { class: "empty",
                                if state.unread_only && !state.messages.is_empty() {
                                    "当前没有未读邮件，切换到「全部」查看"
                                } else {
                                    "这个时间范围内没有邮件，试试「加载更多历史」"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
