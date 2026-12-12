use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    pub fn notice_builder_keeps_lines_and_id() {
        let n = Notice::new("w:1", NoticeIcon::Warning, 0xFFF5D08A, "道路结冰黄色预警")
            .line("预计凌晨至上午出现小雪")
            .line("部分路面结冰，注意交通安全")
            .footer("点击查看天气详情");
        assert_eq!(n.id, "w:1");
        assert_eq!(n.lines.len(), 2);
        assert_eq!(n.footer, "点击查看天气详情");
    }

    #[test]
    pub fn alpha_scales_only_high_byte() {
        assert_eq!(with_alpha(0xFFF5D08A, 1.0), 0xFFF5D08A);
        assert_eq!(with_alpha(0xFFF5D08A, 0.0), 0x00F5D08A);
    }

    #[test]
    pub fn approx_wrap_respects_width_and_row_cap() {
        // 每行 4 字，9 个字 → 3 行；MAX_BODY_ROWS=5 以内不截断。
        let lines = vec!["一二三四五六七八九".to_string()];
        let rows = wrap_rows_approx(&lines, 56.0, 14.0);
        assert_eq!(rows, vec!["一二三四", "五六七八", "九"]);

        // 超过行数上限时截断，避免横幅吃掉整屏。
        let long = vec!["一二三四五六七八九一二三四五六七八九一二三四五六七八九".to_string()];
        let rows = wrap_rows_approx(&long, 56.0, 14.0);
        assert_eq!(rows.len(), MAX_BODY_ROWS);
    }

    #[test]
    pub fn notice_action_defaults_to_none_and_builder_sets_it() {
        let n = Notice::new("x", NoticeIcon::Info, 0, "t");
        assert_eq!(n.action, NoticeAction::None);
        let n = n.action(NoticeAction::Weather);
        assert_eq!(n.action, NoticeAction::Weather);
    }
}
