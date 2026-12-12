//! 邮箱页：账号列表 + 填写弹窗（服务商下拉）。

use dioxus::prelude::*;

use crate::actions;
use crate::components::{btn, field, hint, section, status};
use crate::state::{row_name, SettingsState, ONLINE_FAIL, ONLINE_OK, ONLINE_UNKNOWN};

pub fn view() -> Element {
    let mut st = use_context::<Signal<SettingsState>>();
    let s = st.read();
    let accounts: Vec<(usize, String, i32, bool, bool)> = s.accounts.iter().enumerate()
        .map(|(i, a)| {
            let online = *s.online.get(&a.id).unwrap_or(&ONLINE_UNKNOWN);
            (i, row_name(a), online, a.enabled, s.delete_armed_index == Some(i))
        })
        .collect();
    let msg = s.mail_status.clone();
    let form_open = s.mail_form_open;
    drop(s);

    let page = rsx! {
        {section("邮箱账号", rsx! {
            {hint("圆点表示账号状态：绿=已连通/后台监听中，红=连接失败，灰=已停用。主程序后台常驻读取邮件，无需测试即可显示运行态。")}
            for (i, name, online, enabled, armed) in accounts {
                div { key: "account-{i}", class: "row",
                    div { class: "row-name",
                        div { "{name}" }
                        div { class: "status-line",
                            span { class: "dot {dot_class(online, enabled)}" }
                            span { "{dot_text(online, enabled)}" }
                        }
                    }
                    {btn(if enabled { "停用" } else { "启用" }, false, true, move |_| actions::toggle_account(st, i))}
                    {btn("测试", false, true, move |_| actions::test_account(st, i))}
                    {btn("修改", false, true, move |_| {
                        let mut s = st.write();
                        s.load_draft_from_account(i);
                        s.mail_form_open = true;
                        let name = s.accounts.get(i).map(row_name).unwrap_or_default();
                        s.notice = format!("正在修改「{name}」：改完点「保存账号（先测试）」，测试通过才生效");
                    })}
                    {btn(if armed { "确认删除" } else { "删除" }, armed, true, move |_| actions::delete_account(st, i))}
                }
            }
            div { class: "row",
                {btn("添加账号", true, false, move |_| {
                    let mut s = st.write();
                    s.reset_draft();
                    s.mail_form_open = true;
                    s.mail_status.clear();
                })}
            }
        })}
        {section("使用说明", rsx! {
            {hint("点击「添加账号」填写信息；保存时先测试 IMAP 登录，通过后才保存并生效。服务器可选已有服务商或自定义。")}
            {status(&msg)}
        })}
    };

    if form_open {
        rsx! { {page} {form(st)} }
    } else {
        page
    }
}

fn dot_class(online: i32, enabled: bool) -> &'static str {
    match online {
        ONLINE_OK => "ok",
        ONLINE_FAIL => "fail",
        _ if enabled => "ok",
        _ => "dim",
    }
}

fn dot_text(online: i32, enabled: bool) -> &'static str {
    match online {
        ONLINE_OK => "已连通",
        ONLINE_FAIL => "连接失败",
        _ if enabled => "后台监听中",
        _ => "已停用",
    }
}

fn form(mut st: Signal<SettingsState>) -> Element {
    let s = st.read();
    let title = match s.editing_id.as_deref() {
        Some(id) => {
            let name = s.accounts.iter().find(|a| a.id == id).map(row_name).unwrap_or_default();
            format!("修改账号 — {name}")
        }
        None => "添加账号".into(),
    };
    let provider = s.draft.provider_key.clone();
    let draft = s.draft.clone();
    let expanded = s.combo_expanded;
    let msg = s.mail_status.clone();
    let providers = SettingsState::provider_names();
    drop(s);

    rsx! {
        div { class: "overlay",
            div { class: "dialog",
                h2 { "{title}" }
                div { class: "grid2",
                    div { class: "field",
                        span { class: "label", "服务器（可选已有服务商或自定义）" }
                        div { class: "combo", onclick: move |_| {
                            let mut s = st.write();
                            s.combo_expanded = !s.combo_expanded;
                        },
                            span { "{SettingsState::provider_label(&provider)}" }
                        }
                        if expanded {
                            div { class: "combo-list",
                                for name in providers {
                                    div {
                                        key: "provider-{name}",
                                        class: "combo-item {active_class(&name, &provider)}",
                                        onclick: {
                                            let name = name.clone();
                                            move |_| actions::provider_changed(st, &name)
                                        },
                                        "{name}"
                                    }
                                }
                            }
                        }
                    }
                    {field("邮箱地址", draft.email, false, move |e| st.write().draft.email = e.value())}
                }
                div { class: "grid2",
                    {field("密码 / 授权码", draft.password, true, move |e| st.write().draft.password = e.value())}
                    {field("监听文件夹（默认 INBOX）", draft.mailbox, false, move |e| st.write().draft.mailbox = e.value())}
                }
                div { class: "grid2",
                    {field("IMAP 主机", draft.imap_host, false, move |e| st.write().draft.imap_host = e.value())}
                    {field("IMAP 端口", draft.imap_port, false, move |e| st.write().draft.imap_port = e.value())}
                }
                div { class: "grid2",
                    {field("SMTP 主机", draft.smtp_host, false, move |e| st.write().draft.smtp_host = e.value())}
                    {field("SMTP 端口", draft.smtp_port, false, move |e| st.write().draft.smtp_port = e.value())}
                }
                {hint("IMAP 端口 993 = SSL 直连，143 = STARTTLS（均加密登录）。点「保存账号（先测试）」测试通过后写入列表并生效。")}
                {status(&msg)}
                div { class: "row",
                    {btn("保存账号（先测试）", true, false, move |_| actions::save_account(st))}
                    {btn("取消", false, false, move |_| {
                        let mut s = st.write();
                        s.reset_draft();
                        s.mail_form_open = false;
                    })}
                }
            }
        }
    }
}

fn active_class(name: &str, provider: &str) -> &'static str {
    if SettingsState::provider_label(provider) == name { "active" } else { "" }
}
