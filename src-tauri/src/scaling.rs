// 所有布局计算使用系统逻辑像素。WebView zoom 只改变 CSS 视口，不参与原生尺寸持久化。
pub const CONFIG: (f64, f64) = (780., 560.);
pub const PANEL: (f64, f64) = (320., 420.);
const MAX_ZOOM: f64 = 1.6;

pub fn config_zoom(width: f64, height: f64) -> f64 {
    (width / CONFIG.0)
        .min(height / CONFIG.1)
        .clamp(1., MAX_ZOOM)
}

// 默认尺寸按 5% 分档，使两种窗口的边长都是整数。手动调整大小时则连续缩放。
pub fn display_zoom(size: tauri::PhysicalSize<u32>, scale: f64) -> f64 {
    let size = size.to_logical::<f64>(scale);
    let ratio = (size.width / 1440.).min(size.height / 900.);
    (ratio * 20.).floor().clamp(20., MAX_ZOOM * 20.) / 20.
}

// 托盘面板每满四档主窗增幅才放大一档，最大为 1.15 倍。
pub fn panel_zoom(size: tauri::PhysicalSize<u32>, scale: f64) -> f64 {
    let steps = display_zoom(size, scale) * 20. - 20.;
    1. + (steps / 4.).floor() / 20.
}

pub fn fit_zoom(base: (f64, f64), zoom: f64, width: f64, height: f64) -> f64 {
    zoom.min(width / base.0).min(height / base.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logical_display_matrix() {
        for (w, h, dpi, expected, expected_panel) in [
            (1440, 900, 1., 1., 1.),
            (1512, 982, 1., 1.05, 1.),
            (1920, 1080, 1., 1.2, 1.05),
            (1920, 1080, 1.25, 1., 1.),
            (1920, 1080, 1.5, 1., 1.),
            (2560, 1440, 1., 1.6, 1.15),
            (2560, 1440, 1.5, 1.05, 1.),
            (3072, 1920, 1., 1.6, 1.15),
            (3072, 1920, 1.5, 1.4, 1.1),
            (3072, 1920, 2., 1.05, 1.),
            (3840, 2160, 1., 1.6, 1.15),
            (3840, 2160, 1.5, 1.6, 1.15),
            (3840, 2160, 2., 1.2, 1.05),
        ] {
            let zoom = display_zoom(tauri::PhysicalSize::new(w, h), dpi);
            assert_eq!(zoom, expected);
            assert_eq!(config_zoom(CONFIG.0 * zoom, CONFIG.1 * zoom), expected);
            let panel = panel_zoom(tauri::PhysicalSize::new(w, h), dpi);
            assert_eq!(panel, expected_panel);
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
        assert_eq!(config_zoom(1000., 700.), 1.25);
        assert_eq!(config_zoom(3840., 2160.), MAX_ZOOM);
        for width in 780..1600 {
            let z = config_zoom(width as f64, 800.);
            assert!(width as f64 / z >= CONFIG.0 - 1e-6 && 800. / z >= CONFIG.1 - 1e-6);
        }
    }

    #[test]
    fn panel_fits_small_work_area() {
        assert_eq!(fit_zoom(PANEL, 1.15, 336., 900.), 1.05);
        assert_eq!(fit_zoom(PANEL, 1.15, 900., 315.), 0.75);
    }
}
