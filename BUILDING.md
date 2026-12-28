# DeskQube 构建与测试

[使用说明](README.md)

## Windows 构建

在 64 位 Windows 上安装 Rust stable（MSVC）、Visual Studio C++ 生成工具和 Windows SDK，然后在仓库根目录运行以下命令。

```powershell
cargo build --release --locked
rustup target add i686-pc-windows-msvc
cargo build --release --locked --target i686-pc-windows-msvc
```

| 架构 | 生成文件 |
| --- | --- |
| x64 | `target\release\DeskQube.exe` |
| x86 | `target\i686-pc-windows-msvc\release\DeskQube.exe` |

## 测试与性能测量

```powershell
cargo test --locked
cargo test --release --locked -- --include-ignored --nocapture --test-threads=1
```

第一条运行常规测试，第二条同时运行性能基准。带环境变量的桌面测试需要单独启用，未设置对应变量时会直接返回。查询耗时不含窗口绘制。

| 测试 | 测量内容 |
| --- | --- |
| `five_million` | 500 万条合成数据的索引容量、进程内存增量、查询 P50 / P95 和快照读写 |
| `result_path_benchmark` | 从内存索引还原 1 万条深层路径的耗时，不含匹配、磁盘访问和窗口绘制 |
| `chinese_names_benchmark` | 20 万条中文文件名的索引容量、汉字、拼音首字母和全拼查询 |
| `change_lookup_benchmark` | 在 5 万条同目录记录中执行 2,000 次查找、移除、重新插入，不含磁盘操作 |
| `workspace_scan`、`startup_time` | 当前仓库的实际扫描和查询，以及有无缓存时的首次命中与目录核对耗时 |
| `directory_benchmark` | 只读扫描指定目录，统计索引容量和从提交查询到后台返回结果的耗时，每个查询重复 21 次 |
| `launcher_redraws` | 100 轮 Win32 列表更新与离屏绘制的耗时和 GDI 对象数变化 |
| `capture_controls_leave_source_unchanged` | 对比拖动选区时局部重绘和完整重绘的像素，检查整屏贴图复用原图。将 `DESKQUBE_PREVIEW` 指向已有的预览目录后加 `--nocapture`，可查看 4K 离屏拖动耗时 |
| `ocr::tests::small_text` | 使用本机中文和英文 OCR 语言包识别 6 条深浅底测试文本，检查大小写、标点和单词边界。字体渲染及系统模型版本会影响结果 |
| `real_explorer_folder` | 将 `DESKQUBE_EXPLORER_TEST` 设置为打开仓库 `src\search` 的资源管理器窗口句柄（十进制），核对实际目录及查询结果 |
| `shared_shortcut_hook_is_released` | 短暂安装和释放键盘钩子，验证搜索与双击 Ctrl 共用监听，并检查隐藏窗口收到的快捷键消息 |
| `pin_hotkeys_use_the_current_bitmap` | 设置 `DESKQUBE_PIN_TEST=1` 后测试静态贴片的提取文字和标注操作。会短暂打开测试标注窗口，不向系统发送按键 |
| `desktop_backdrop` | 需要已解锁的 Windows 11 桌面并启用透明效果。仅在环境变量 `DESKQUBE_GLASS_TEST` 存在时检查深浅色材质、结果展开和计时器停止。测试会短暂显示双色背景和搜索窗口，并采样测试窗口所在区域 |

在 PowerShell 设置 `$env:DESKQUBE_BENCH_ROOT = 'D:\Documents'` 后运行 `cargo test --release --locked -- directory_benchmark --ignored --nocapture` 即可单独测量本地目录。未设置时使用当前仓库。该测试关闭文件名缓存，只输出汇总数据。
