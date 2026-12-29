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
| `chinese_names_benchmark` | 20 万条中文文件名的建索引、汉字、首字母、全拼及扩展名组合查询 |
| `cache_lookup_benchmark` | 5 万个同目录文件的缓存核对，分别按原顺序和倒序枚举 |
| `long_name_benchmark` | 在 30 万个同前缀资源文件名中定位一个长文件名 |
| `volume_capabilities`、`local_journal_detects_file_and_folder_changes`、`journal_resume_without_rescanning_untouched_directories` | 只读探测当前卷的批量枚举权限，在独立目录验证 USN 变化和定向恢复。需要可读的 NTFS 变更日志 |
| `another_volume_cannot_validate_the_cache` | 核对查询日志与搜索根目录的卷序列号，需要两个可读的本地卷 |
| `result_path_benchmark`、`change_lookup_benchmark` | 还原 1 万条深层路径，在 5 万条同目录记录中执行 2,000 次变更 |
| `workspace_scan`、`startup_time` | 实际扫描、首次命中和缓存核对 |
| `launcher_redraws` | 100 轮列表更新、离屏绘制和 GDI 对象计数 |
| `history_filter_benchmark` | 在 16 MiB 合成文本中过滤剪贴板列表，不访问系统剪贴板 |
| `gesture_paint_benchmark`、`scroll_frame_benchmark` | 离屏绘制 1,024 个轨迹点，复制 4K 位图并计算滚动拼接所需的行特征 |
| `annotation_redraws`、`capture_controls_leave_source_unchanged` | 4K 标注、局部重绘和像素一致性。将 `DESKQUBE_PREVIEW` 设为已有目录可导出预览并测量框选耗时 |

索引查询计时不包含窗口绘制。文件名、拼音首字母和全拼共用分块过滤算法。每 64 KiB 记录长度和字母对，每 1 KiB 记录三字节片段。长查询采样各片段的命中频率，优先用低频片段筛选，再对完整查询逐项确认。

### 搜索索引的恢复与回退

- 全盘 NTFS 搜索在已有权限允许时使用 `FSCTL_QUERY_FILE_LAYOUT` 读取链接和父目录关系，逐目录检查访问权限、卷序列号和文件 ID。不能打开卷、记录异常或超出预算时回退到并行目录枚举。程序不创建或调整 USN 日志。
- v2 快照保留文件名池、拼音池、大小写位图和查询过滤表。加载时校验范围、运行权限、校验和、偏移和父子关系。名称和拼音保留写时复制映射，其他表恢复到可变内存，追加超出预留空间时转为堆存储。旧版 v1 快照仍可读取。写入完成后原子替换，旧版本程序遇到 v2 会重新扫描。
- 日志位置取自扫描前。重启时匹配卷、根目录文件 ID 和日志 ID，按变更记录中的父目录 ID 去重，再通过实际枚举核对内容。遇到无法安全定位的硬链接、日志不连续或读取失败时走完整校验。运行中的文件变化继续使用 `ReadDirectoryChangesW`，缓冲区溢出时尝试从快照恢复。

设计参考包括 [goz 的批量文件布局解析](https://github.com/mustafaahci/goz/tree/main/crates/goz-core/src/layout)、[Glint 的变更记录处理](https://github.com/shadijhade/glint/blob/master/crates/glint-index/src/usn.rs)、[Zoekt 的检索片段选择](https://github.com/sourcegraph/zoekt/blob/main/index/indexdata.go) 和 [Tantivy 的内存映射](https://github.com/quickwit-oss/tantivy/blob/0.24.2/src/directory/mmap_directory.rs)。

要只读测量实际目录，可在 PowerShell 中运行以下命令。测试禁用文件名缓存，只输出汇总数据。

```powershell
$env:DESKQUBE_BENCH_ROOT = 'D:\Documents'
cargo test --release --locked -- directory_benchmark --ignored --nocapture
```

### 桌面验证

鼠标手势验收前退出 DeskQube 和其他手势工具，保持桌面解锁。第一条测试启动两次 Release 程序，在独立配置下验证托盘入口、手势绘制、翻页、选择运行中的软件、专用动作、保存与重启。第二条检查钩子和派发，运行时保持前台窗口稳定并松开按键。两条命令均不向其他应用注入输入。

```powershell
$env:DESKQUBE_GESTURE_TEST = '1'
cargo test --release --locked --test gestures -- --ignored --test-threads=1
cargo test --release --locked --bin DeskQube -- mouse:: --include-ignored --test-threads=1
Remove-Item Env:DESKQUBE_GESTURE_TEST
```

解锁桌面并设置对应环境变量，再运行包含基准的测试命令。未设置时，下列测试会提前返回，不能据此确认桌面交互正常。

| 环境变量 | 用例和条件 |
| --- | --- |
| `DESKQUBE_PIN_TEST=1` | `quick_pin_windows`、`pin_hotkeys_use_the_current_bitmap` 验证框选、贴图、缩放、原位标注和文字识别 |
| `DESKQUBE_EXPLORER_TEST` | 填入打开仓库 `src\search` 的资源管理器窗口句柄（十进制）。`real_explorer_folder` 核对目录和匹配结果 |
| `DESKQUBE_GLASS_TEST=1` | Windows 11 开启透明效果后，`desktop_backdrop` 短暂显示双色背景和搜索窗口，采样测试区域，检查深浅色材质、窗口展开和计时器停止 |
