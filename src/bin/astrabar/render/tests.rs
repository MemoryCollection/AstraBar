use super::*;

#[cfg(test)]
mod tests {
    use super::rgba_to_scan0;

    #[test]
    pub fn icon_rgba_is_converted_to_gdiplus_bgra_layout() {
        // 微信绿 #07C160（R=07,G=C1,B=60）在 GDI+ scan0 里必须写成 60 C1 07 FF，
        // 否则 R/B 互换会被画成黄绿色 #60C107。
        assert_eq!(rgba_to_scan0(&[0x07, 0xC1, 0x60, 0xFF]), vec![0x60, 0xC1, 0x07, 0xFF]);
        assert_eq!(rgba_to_scan0(&[0x00, 0x00, 0x00, 0x00]), vec![0x00, 0x00, 0x00, 0x00]);
        // 不足一个像素的尾巴忽略，和 chunks_exact 一致。
        assert_eq!(rgba_to_scan0(&[1, 2, 3]), Vec::<u8>::new());
    }
}
