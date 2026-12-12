use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    pub fn time_labels_follow_screenshot_style() {
        let now = chrono::Local::now();
        assert_eq!(time_label(now.timestamp(), true), "置顶");
        let today = time_label(now.timestamp(), false);
        assert_eq!(today.len(), 5);
        assert_eq!(time_label(now.timestamp() - 86400, false), "昨天");
    }

    #[test]
    pub fn layout_hits_match_geometry() {
        let l = layout(1.0, 360.0, 400.0, 44.0, 3, false, 0);
        assert!(matches!(l.hit(l.rows[0].x + 5.0, l.rows[0].y + 5.0), ClipHit::Item(0)));
        assert!(matches!(l.hit(l.translate.x + 2.0, l.translate.y + 2.0), ClipHit::Translate));
        assert!(matches!(l.hit(l.close.x + 2.0, l.close.y + 2.0), ClipHit::Close));
    }

    #[test]
    pub fn layout_scroll_clamps_and_maps_rows() {
        let full = layout(1.0, 360.0, 400.0, 44.0, 18, false, 0);
        let visible = full.rows.len();
        assert!(visible > 1 && visible < 18);
        let max = layout(1.0, 360.0, 400.0, 44.0, 18, false, usize::MAX).scroll;
        assert_eq!(max, 18 - visible);
        let page = layout(1.0, 360.0, 400.0, 44.0, 18, false, max);
        assert_eq!(page.rows.len(), visible);
        assert_eq!(page.scroll + page.rows.len(), 18);
        // 清空后滚动位置必须收敛到 0，不能留下空白列表。
        assert_eq!(layout(1.0, 360.0, 400.0, 44.0, 2, false, max).scroll, 0);
    }
}
