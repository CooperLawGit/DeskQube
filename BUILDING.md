# 构建与测试

[返回使用说明](README.md)

## 生成 Windows 程序

在 64 位 Windows 上安装 Rust stable（MSVC）、Visual Studio C++ 生成工具和 Windows SDK。在仓库根目录运行以下命令。

```powershell
cargo build --release --locked
rustup target add i686-pc-windows-msvc
cargo build --release --locked --target i686-pc-windows-msvc
```

| 架构 | 生成文件 | 下载文件名 |
| --- | --- | --- |
| x64 | `target\release\DeskQube.exe` | `DeskQube-x64.exe` |
| x86 | `target\i686-pc-windows-msvc\release\DeskQube.exe` | `DeskQube-x32.exe` |

设置页和 EXE 文件属性使用 `Cargo.toml` 的包版本。修改版本后同步 `Cargo.lock`，再用 `--locked` 构建。

## 检查与测试

```powershell
cargo fmt -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked -- --test-threads=1
cargo test --release --locked -- --include-ignored --nocapture --test-threads=1
```

最后一条包含性能基准。验证 32 位时，在 `clippy` 和 `test` 命令的 `--locked` 后加 `--target i686-pc-windows-msvc`。部分用例会短暂安装键盘钩子或使用本机中英文 OCR 语言包。

### 性能测量

| 用例 | 测量内容 |
| --- | --- |
| `five_million` | 500 万条合成数据的索引容量、进程内存增量、查询 P50 / P95 和缓存读写 |
| `chinese_names_benchmark` | 20 万条中文文件名的建索引、汉字、首字母及全拼查询 |
| `result_path_benchmark`、`change_lookup_benchmark` | 还原 1 万条深层路径，在 5 万条同目录记录中执行 2,000 次变更 |
| `workspace_scan`、`startup_time` | 实际扫描、首次命中和缓存核对 |
| `launcher_redraws` | 100 轮列表更新、离屏绘制和 GDI 对象计数 |
| `annotation_redraws`、`capture_controls_leave_source_unchanged` | 4K 标注、局部重绘和像素一致性。将 `DESKQUBE_PREVIEW` 设为已有目录可导出预览并测量框选耗时 |

索引查询计时不包含窗口绘制。要只读测量实际目录，可在 PowerShell 中运行以下命令。测试禁用文件名缓存，只输出汇总数据。

```powershell
$env:DESKQUBE_BENCH_ROOT = 'D:\Documents'
cargo test --release --locked -- directory_benchmark --ignored --nocapture
```

### 桌面验证

解锁桌面并设置对应环境变量，再运行包含基准的测试命令。未设置时，下列测试会提前返回，不能据此确认桌面交互正常。

| 环境变量 | 用例和条件 |
| --- | --- |
| `DESKQUBE_PIN_TEST=1` | `quick_pin_windows`、`pin_hotkeys_use_the_current_bitmap` 验证框选、贴图、缩放、原位标注和文字识别 |
| `DESKQUBE_EXPLORER_TEST` | 填入打开仓库 `src\search` 的资源管理器窗口句柄（十进制）。`real_explorer_folder` 核对目录和匹配结果 |
| `DESKQUBE_GLASS_TEST=1` | Windows 11 开启透明效果后，`desktop_backdrop` 短暂显示双色背景和搜索窗口，采样测试区域，检查深浅色材质、窗口展开和计时器停止 |
