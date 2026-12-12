//! 剪贴板页：操作入口在胶囊面板，这里只放说明。

use dioxus::prelude::*;
use crate::components::{hint, section};

pub fn view() -> Element {
    rsx! {
        {section("剪贴板历史", rsx! {
            {hint("点顶部胶囊芯片展开；点条目复制，右键置顶。")}
            {hint("面板内可翻译选中文本；邮件正文也可翻译，再点切回原文。")}
            {hint("历史与凭据保存在 data/，不入库。")}
        })}
    }
}
