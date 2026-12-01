use tauri::AppHandle;

/// 组件 id：与静态仓库里的目录名、内置 catalog 一致。
///
/// 放在这里而不是插件层：**哪个组件归哪个功能用**是功能域自己的事，
/// 插件层只提供通用的「装组件 / 解析怎么跑」能力，不认识任何具体组件。
const EXIFTOOL_COMPONENT: &str = "exiftool";

/// 错误码：系统里没有、插件目录里也没装 ExifTool。
///
/// 前端据此给出「去设置 → 插件安装」的入口（与 `shutter-count/provider.ts` 里那份一致）。
pub(crate) const EXIFTOOL_MISSING_CODE: &str = "exiftool-missing";

/// 用 ExifTool 读一个文件的元数据，返回原始 stdout（调用方自己解析 JSON）。
///
/// 只读、不改文件；`args` 由调用方给（例如 `-json -n -ShutterCount`）。
/// 「用哪一份 exiftool」交给插件层统一解析：装了插件里的就用它，否则回落到系统自带的
/// （见 `plugin::component_command`）。
#[tauri::command]
pub async fn read_exiftool_metadata(
    app: AppHandle,
    path: String,
    args: Vec<String>,
) -> Result<String, String> {
    let (program, prefix) = crate::plugin::component_command(&app, EXIFTOOL_COMPONENT)?
        .ok_or_else(|| {
            format!(
                "[[co:{EXIFTOOL_MISSING_CODE}]]没有可用的 ExifTool：系统里没找到，插件目录里也没装"
            )
        })?;

    validate_args(&args)?;

    tauri::async_runtime::spawn_blocking(move || {
        let mut command = std::process::Command::new(&program);
        command.args(&prefix).args(&args).arg(&path);

        // Windows 上不要让子进程弹控制台窗口
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }

        let output = command
            .output()
            .map_err(|e| format!("启动 ExifTool 失败: {e}"))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!("ExifTool 读取失败: {}", stderr.trim()));
        }

        String::from_utf8(output.stdout).map_err(|e| format!("ExifTool 输出不是有效文本: {e}"))
    })
    .await
    .map_err(|e| format!("ExifTool 任务失败: {e}"))?
}

/// `args` 是前端传进来的自由字符串，而 ExifTool 的参数空间足够**改文件**、**执行代码**：
/// `-config <任意 .config>` 会 Perl `require` 那个文件，`-o <路径>` 会把结果写到别处，
/// `-overwrite_original` 会就地重写原图，`-@` 则是把参数交给外部参数文件。
/// 这个命令的语义是「只读元数据」，所以直接按白名单拦掉这些开关，
/// 并且要求每一个参数都以 `-` 开头（否则会被当成输入文件路径）。
fn validate_args(args: &[String]) -> Result<(), String> {
    const MAX_ARGS: usize = 64;
    const MAX_ARG_LEN: usize = 512;
    const BLOCKED: &[&str] = &[
        "-config",
        "-@",
        "-execute",
        "-common_args",
        "-overwrite_original",
        "-overwrite_original_in_place",
        "-o",
        "-out",
        "-w",
        "-srcfile",
        "-tagsfromfile",
        "-p",
    ];

    if args.len() > MAX_ARGS {
        return Err(format!("ExifTool 参数过多：{} 个", args.len()));
    }

    for arg in args {
        if arg.len() > MAX_ARG_LEN {
            return Err("ExifTool 参数过长".to_string());
        }
        if !arg.starts_with('-') {
            return Err(format!("ExifTool 参数必须以 - 开头: {arg}"));
        }
        let head = arg.split('=').next().unwrap_or(arg).to_ascii_lowercase();
        if BLOCKED.iter().any(|item| head == *item) {
            return Err(format!("该 ExifTool 参数不允许用于只读读取: {arg}"));
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::validate_args;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    #[test]
    fn allows_read_only_flags() {
        assert!(validate_args(&args(&["-json", "-n", "-ShutterCount"])).is_ok());
        assert!(validate_args(&args(&["-json", "-n=-1", "-XMP:All"])).is_ok());
        assert!(validate_args(&args(&[])).is_ok());
    }

    #[test]
    fn rejects_read_or_write_escapes() {
        assert!(validate_args(&args(&["-config", "/tmp/evil.config"])).is_err());
        assert!(validate_args(&args(&["-config=/tmp/evil.config"])).is_err());
        assert!(validate_args(&args(&["-overwrite_original"])).is_err());
        assert!(validate_args(&args(&["-o", "/tmp/out.jpg"])).is_err());
        assert!(validate_args(&args(&["-@", "/tmp/args.txt"])).is_err());
        assert!(validate_args(&args(&["-execute"])).is_err());
        // 不以 - 开头的参数会被 ExifTool 当作输入路径
        assert!(validate_args(&args(&["/etc/passwd"])).is_err());
    }
}
