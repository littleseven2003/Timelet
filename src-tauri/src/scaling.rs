// 所有布局计算使用系统逻辑像素。WebView zoom 只改变 CSS 视口，不参与原生尺寸持久化。
pub const CONFIG: (f64, f64) = (780., 560.);
pub const PANEL: (f64, f64) = (320., 420.);
const MAX_ZOOM: f64 = 1.2;

pub fn config_zoom(width: f64, height: f64) -> f64 {
    (width / CONFIG.0)
        .min(height / CONFIG.1)
        .clamp(1., MAX_ZOOM)
}

// 默认尺寸按 5% 分档，使主窗的边长都是整数。手动调整大小时则连续缩放。
pub fn display_zoom(size: tauri::PhysicalSize<u32>, scale: f64) -> f64 {
    let size = size.to_logical::<f64>(scale);
    let ratio = (size.width / 1920.).min(size.height / 1080.);
    // 只取超出 1080p 部分的 40%，四舍五入至最接近的 5%。
    let zoom = 1. + (ratio - 1.) * 0.4;
    ((zoom * 20.).round() / 20.).clamp(1., MAX_ZOOM)
}

// 托盘面板固定为原生逻辑尺寸，仅在工作区不足时缩小。
pub fn panel_zoom(width: f64, height: f64) -> f64 {
    fit_zoom(PANEL, 1., width, height)
}

pub fn fit_zoom(base: (f64, f64), zoom: f64, width: f64, height: f64) -> f64 {
    zoom.min(width / base.0).min(height / base.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logical_display_matrix() {
        for (w, h, dpi, expected) in [
            (1440, 900, 1.0, 1.0),
            (1512, 982, 1.0, 1.0),
            (1920, 1080, 1.0, 1.0),
            (1920, 1080, 1.25, 1.0),
            (1920, 1080, 1.5, 1.0),
            (2560, 1440, 1.0, 1.15),
            (2560, 1440, 1.25, 1.05),
            (2560, 1440, 1.5, 1.0),
            (3072, 1920, 1.0, 1.2),
            (3072, 1920, 1.25, 1.1),
            (3072, 1920, 1.5, 1.05),
            (3072, 1920, 2.0, 1.0),
            (3840, 2160, 1.0, 1.2),
            (3840, 2160, 1.25, 1.2),
            (3840, 2160, 1.5, 1.15),
            (3840, 2160, 2.0, 1.0),
            (3440, 1080, 1.0, 1.0),
        ] {
            let zoom = display_zoom(tauri::PhysicalSize::new(w, h), dpi);
            assert_eq!(zoom, expected);
            assert_eq!(config_zoom(CONFIG.0 * zoom, CONFIG.1 * zoom), expected);
            let panel = panel_zoom(w as f64 / dpi, h as f64 / dpi - 80.);
            assert_eq!(panel, 1.);
            for (base, zoom) in [(CONFIG, zoom), (PANEL, panel)] {
                assert_eq!(
                    fit_zoom(base, zoom, w as f64 / dpi, h as f64 / dpi - 80.),
                    zoom
                );
            }
        }
    }

    #[test]
    fn resize_keeps_small_windows_unscaled_and_preserves_css_viewport() {
        for width in [250., 375., 520., 779.] {
            assert_eq!(config_zoom(width, 1200.), 1.);
        }
        assert_eq!(config_zoom(1600., 520.), 1.);
        assert_eq!(config_zoom(1600., 560.), 1.);
        assert_eq!(config_zoom(900., 640.), 640. / 560.);
        assert_eq!(config_zoom(1000., 700.), MAX_ZOOM);
        assert_eq!(config_zoom(3840., 2160.), MAX_ZOOM);
        for width in 780..1600 {
            let z = config_zoom(width as f64, 800.);
            assert!(width as f64 / z >= CONFIG.0 - 1e-6 && 800. / z >= CONFIG.1 - 1e-6);
        }
    }

    #[test]
    fn panel_fits_small_work_area() {
        assert_eq!(panel_zoom(240., 900.), 0.75);
        assert_eq!(panel_zoom(900., 315.), 0.75);
    }
}
