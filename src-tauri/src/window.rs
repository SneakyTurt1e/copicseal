use tauri::{AppHandle, Manager, WebviewWindow};

#[cfg(target_os = "macos")]
use tauri::TitleBarStyle;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WindowFrameMode {
    Native,
    Frameless,
}

impl WindowFrameMode {
    fn from_str(value: &str) -> Self {
        match value {
            "native" => Self::Native,
            _ => Self::Frameless,
        }
    }
}

pub fn apply_main_window_frame_mode(app: &AppHandle, mode: &str) -> Result<(), String> {
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| "主窗口不存在".to_string())?;

    apply_frame_mode(&window, WindowFrameMode::from_str(mode))
}

fn apply_frame_mode(window: &WebviewWindow, mode: WindowFrameMode) -> Result<(), String> {
    match mode {
        WindowFrameMode::Native => {
            #[cfg(target_os = "macos")]
            {
                window
                    .set_title_bar_style(TitleBarStyle::Visible)
                    .map_err(|e| format!("切换标题栏样式失败: {e}"))?;

                window
                    .set_title("Copicseal")
                    .map_err(|e| format!("恢复窗口标题失败: {e}"))?;
            }

            #[cfg(target_os = "windows")]
            {
                window
                    .set_shadow(true)
                    .map_err(|e| format!("启用窗口阴影失败: {e}"))?;

                window
                    .set_decorations(true)
                    .map_err(|e| format!("启用窗口装饰失败: {e}"))?;
            }
        }
        WindowFrameMode::Frameless => {
            #[cfg(target_os = "macos")]
            {
                window
                    .set_title_bar_style(TitleBarStyle::Overlay)
                    .map_err(|e| format!("切换标题栏样式失败: {e}"))?;

                window
                    .set_title("")
                    .map_err(|e| format!("隐藏窗口标题失败: {e}"))?;
            }

            #[cfg(target_os = "windows")]
            {
                window
                    .set_shadow(false)
                    .map_err(|e| format!("关闭窗口阴影失败: {e}"))?;

                window
                    .set_decorations(false)
                    .map_err(|e| format!("关闭窗口装饰失败: {e}"))?;
            }
        }
    }

    Ok(())
}

#[tauri::command]
pub fn apply_window_frame_mode(app: tauri::AppHandle, mode: String) -> Result<(), String> {
    apply_main_window_frame_mode(&app, &mode)
}

/// 打开窗口的开发者工具（仅调试构建）。
///
/// 设置页「关于」的 Logo 连点 5 次会调它，用来排查渲染与资源加载问题。
///
/// 以前这里无条件 `open_devtools()`：`Cargo.toml` 又给 tauri 固定开了 `devtools`
/// feature，于是发布包里 DevTools 同样可用——配合「模板 SVG 可以把外链变成任意
/// 请求」，就等于给攻击者准备了现成的执行环境。现在发布版直接拒绝，并把
/// `tauri.conf.json` 的 `devtools` 关掉。
#[tauri::command]
pub fn open_devtools(window: WebviewWindow) -> Result<(), String> {
    #[cfg(debug_assertions)]
    {
        window.open_devtools();
        Ok(())
    }

    #[cfg(not(debug_assertions))]
    {
        let _ = window;
        Err("发布版不提供开发者工具".to_string())
    }
}
