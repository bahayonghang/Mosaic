# Mosaic

Mosaic 是一个纯 Rust 编写的 Windows 桌面工具，用于快速给图片和 PDF 打马赛克。所有编辑均通过**非覆盖导出（Non-Overwriting Export）**写入新文件，绝不覆盖原文件。

完整界面与快捷键说明见 [使用说明](docs/guide.md)；视觉与架构契约见 [DESIGN.md](DESIGN.md)、[GLOSSARY.md](GLOSSARY.md) 与 [docs/adr/](docs/adr/)。

## 核心特性

- **纯 Rust 原生桌面架构（Host Shell + Embedded NSH Surfaces）**：
  - **Host Shell**（`gpui-kit` on `gpui-fast`）：负责 Windows 窗口、原生文件对话框（`rfd`）、未导出关闭确认和不透明的打码视口。`32px` 标题栏显示当前文件名与未导出标记，保留 Windows 11 贴靠布局。打开文件后，工具栏默认高 `48px`，空间不足时从「更多编辑操作」调整大小或旋转图片。点击「导出」或按 `Ctrl+S` 导出当前文档，点击旁边的箭头可选「另存为」或「全部导出」。底部状态栏横跨窗口，默认高 `32px`。
  - **Embedded NSH Surfaces**（纯 Rust `nsh-platform-gpui`，关闭 QuickJS）：通过自有窄 UI 封装层（`crates/mosaic-nsh/src/ui.rs` 封装 `nsh/base`）承载空状态、**文件夹树（Folder Tree）**侧栏、统一设置页与模态确认对话框。点击标题栏「设置」或按 `Ctrl+,` 进入「外观」；在「字体与大小」搜索本机字体、实时调整字号（14–20 逻辑像素，默认 15），在「关于」查看版本、Windows 和实际使用的字体。
- **高效打码与直接 RGBA 非覆盖导出**：
  - 支持 `JPG`、`JPEG`、`PNG`、`WebP`、`BMP` 与 `PDF` 单文件、多选及文件夹递归拖放导入；图片解码支持 EXIF 方向归一化与 `16384×16384`（约 2.68 亿像素）面积上限预检。
  - 确定性 `(0, 0)` 网格对齐脏区（Dirty Region）并行 CPU 马赛克引擎（`rayon`），支持矩形（`R`）、画笔（`B`、`[`/`]`）、抓手（`H`/`Space`/中键）、`5%–800%` 缩放、按页独立撤销/重做与图片 90° 旋转。
  - 图片直接由 RGBA 缓冲区编码导出（JPG `q=92` 白色底合成、PNG、无损 WebP、BMP），清除源 EXIF/文本元数据，并结合规范路径比对与 `same-file` NTFS 硬链接检测阻止覆盖原文件。
- **PDFium 动态渲染与已打码页替换（Redacted Page Replacement）**：
  - 绑定随程序目录分发的版本锁定 `pdfium.dll`（`chromium/8179`，SHA-256 校验，不依赖系统 `PATH`），支持缩放感知按需渲染、有界 LRU 页缓存与底部 `PageNav` 多页跳转。
  - 导出 PDF 时仅对已打码页面原地清空对象与批注并替换为 `200 DPI`（上限 `8192px`）JPEG `q=92` 栅格，彻底防止提取被遮盖的敏感文本；未打码页面保留原始矢量文本与文档书签。
- **Design Atlas `style:native-glass (terracotta)` 外观与材质分层**：
  - 支持「跟随系统 / 浅色 / 深色 / OLED 纯黑」四种即时切换主题与 `%APPDATA%\Mosaic\settings.json` 版本化持久化；所有 6 组色板均通过未四舍五入的 WCAG 2.2 AA 对比度门禁。
  - Windows 11（`>= 22621`）原生支持 `Mica`、`Mica Alt`、`Acrylic` 与 `纯色` 材质；Windows 10 自动采用 `Opaque` 纯色分层；高对比度、OLED 纯黑及减弱透明模式强制回退至不透明配色。

## 环境要求

- **操作系统**：Windows 10 及以上（Windows 11 `>= 22621` 支持 Mica / Mica Alt / Acrylic，Windows 10 自动使用 Opaque 纯色分层；独立原生可执行程序，无浏览器运行库或系统 `PATH` 依赖）
- **工具链**：[Rust](https://www.rust-lang.org/tools/install) `>= 1.100`（仓库内由 `rust-toolchain.toml` 自动选定，Windows 需 MSVC 构建工具）
- **辅助脚本**：Python 3.11 及以上（仅使用标准库）
- **打包工具**：`cargo-packager 0.11.8`。校验 NSIS 需要 `7z`，校验 MSI 需要 Windows Installer（`msiexec`）。这些工具只在打包时使用。
- **可选工具**：[just](https://github.com/casey/just)（无 `just` 时可直接执行下表等价命令）

Windows x64 版随仓库提供 [PDFium `chromium/8179` 原包](assets/pdfium/chromium-8179/pdfium-win-x64.tgz)。`just dev`、`just dev-release` 和 `just build` 使用 Cargo 离线模式。首次构建或清空 `target/` 后，构建脚本从本地包解出 `pdfium.dll` 和 `PDFium-LICENSES.txt`，与 `mosaic-app.exe` 放在一起。程序运行时不需要 Python 或网络。手动分发时请一起复制这三个文件。

离线编译要求本机已有 Rust 工具链和 `Cargo.lock` 对应的依赖。制作安装包还需预装 `cargo-packager` 对应的 NSIS / WiX 工具。PDFium 原包缺失或校验失败时构建会停止，不会联网补齐。原生 ARM64 构建需要另行在同一目录提供匹配的 `pdfium-win-arm64.tgz`。

## 开发、验证与打包命令

在仓库根目录执行 `just` 或 `just help` 查看分组说明：

| 命令 | 作用 | 等价命令 |
| --- | --- | --- |
| `just help` | 显示中文分组帮助 | `just --list --unsorted` |
| `just fetch-pdfium` | 从仓库离线校验并部署 PDFium 到开发、测试和发布目录 | `python scripts/fetch_pdfium.py` |
| `just dev` | 离线启动桌面界面（debug） | `cargo run --frozen -p mosaic-app` |
| `just dev-release` | 离线启动桌面界面（release） | `cargo run --frozen --release -p mosaic-app` |
| `just check` | 快速编译检查整个 Cargo workspace | `cargo check --workspace --all-targets` |
| `just fmt` | 格式化全部 Rust 代码 | `cargo fmt --all` |
| `just fmt-check` | 检查 Rust 代码格式 | `cargo fmt --all -- --check` |
| `just clippy` | 运行 Clippy（所有警告视为错误） | `cargo clippy --workspace --all-targets -- -D warnings` |
| `just test` | 校验离线 PDFium 并运行全量测试 | `python scripts/fetch_pdfium.py && python -B scripts/test_fetch_pdfium.py && cargo test --frozen --workspace` |
| `just ci` | 提交前全量质量门禁 | `just fmt-check && just clippy && just test` |
| `just build` | 离线构建带 PDFium 的 release 桌面程序 | `cargo build --frozen --release -p mosaic-app` |
| `just check-pixelmark` | 校验源图、检查器和已构建的 debug / release 程序图标 | `cargo test --locked -p mosaic-core --test pixel_mark`、`python -B scripts/test_pixelmark.py`、`python -B scripts/check_pixelmark.py` |
| `just package` | 构建并校验 Windows NSIS 与 MSI 安装包（内置 `pdfium.dll`） | `python scripts/package_windows.py` |
| `just package-nsis` | 仅构建简体中文向导 NSIS 安装包 | `python scripts/package_windows.py --formats nsis` |
| `just package-msi` | 仅构建 Windows MSI 安装包 | `python scripts/package_windows.py --formats msi` |
| `just tree-gpui` | 校验 `gpui-fast` 仅解析出单一版本实例 | `cargo tree -i gpui-fast` |
| `just bench-24mp` | 运行 24 MP（`6000×4000`）脏区性能/内存与多页 PDF 基准 | `cargo test --release -p mosaic-core --test perf_24mp -- --nocapture` |

### Windows 图标校验

先运行 `cargo build -p mosaic-app` 和 `just build`，再运行 `just check-pixelmark`。该命令检查源图中 4×4 方格的间距、浅深背景对比度和中央四格的陶土色，并逐一核对两个程序默认图标组实际选中的 16、20、24、32、40、48、64、256 px 图像。

`just package --skip-build` 使用现有 release 程序打包。脚本检查 NSIS 安装程序图标及生成脚本中的快捷方式和“已安装的应用”图标引用，读取 MSI 数据库中的产品图标与快捷方式关联，再解出两个安装包，核对程序和同目录的 `pdfium.dll`。这些检查不启动应用，也不代表已验证任务栏或固定项。

实机验收时，分别从 debug 和 release 程序直接启动。在获准的隔离账户或虚拟机中，分别全新安装 NSIS 和 MSI，从安装目录、开始菜单和桌面快捷方式启动，再从安装目标新建固定项并启动。记录每次的版本、启动来源和实际目标，在浅色和深色任务栏、125% 和 150% 缩放下检查标题栏、任务栏、Alt+Tab、窗口分组、标题栏按钮和贴靠布局。旧固定项与新目标分开记录，不清空系统图标缓存。无法验证的组合标为 `unverified` 并注明原因。

## 仓库目录

```text
crates/mosaic-core/   无头领域核心：工作区与导入扫描、EXIF/像素上限加载、脏区并行马赛克、
                      直接 RGBA 非覆盖导出、PDFium 动态渲染与已打码页替换、JSON 设置、
                      Design Atlas 单源主题令牌、R1 材质表与 Windows DWM/OS 探测
crates/mosaic-nsh/    纯 Rust NSH 共享窄 UI 封装层（ui.rs）与嵌入式业务面板
                      （EmptyState / FolderTree / Settings / ConfirmDialog）
crates/mosaic-app/    GPUI Kit 宿主壳：32px 非缓存标题栏、默认 48px 自适应工具栏、默认 32px 状态栏、
                      PageNav、不透明打码视口、主题投影桥、快捷键/遮罩/关闭守卫与静态样式守卫
scripts/              fetch_pdfium.py（锁定 chromium/8179 SHA-256 校验）与 package_windows.py
Packager.toml         cargo-packager Windows NSIS（简体中文）与 MSI 打包配置
assets/icons/         应用图标资源
assets/pdfium/        随仓库分发的 Windows x64 PDFium 原包（含第三方许可）
docs/                 使用说明（guide.md）与架构决策记录（adr/0001 ~ adr/0003）
DESIGN.md             Design Atlas style:native-glass (terracotta) 视觉契约
GLOSSARY.md           项目统一领域词表
justfile              开发、质量门禁、基准与打包命令入口
```

## 三层测试接缝（Testing Seams）

1. **Seam 1 — 核心领域与 PDF 引擎（`crates/mosaic-core`）**：覆盖导入扫描与路径规范化、EXIF 方向与 `16384×16384` 像素上限预检、脏区增量马赛克与全图参考实现像素级一致、每页 Undo/Redo、直接 RGBA 非覆盖导出与 NTFS 硬链接防护、版本化 JSON 设置往返，以及基于 `pdfium.dll` 与 `lopdf` 夹具的 PDF 缩放渲染、**Redacted Page Replacement**（已打码页零可提取原文本、未打码页保留矢量文本与书签）和 `just bench-24mp` 释放态性能/内存门禁（`< 33 ms` 增量脏区更新、`<= 2.5×` 源 RGBA 工作内存）。
2. **Seam 2 — 主题对比度与静态样式守卫（`mosaic-core` + `crates/mosaic-app/tests/style_guard.rs`）**：校验全 6 组色板的 WCAG 2.2 AA 未四舍五入对比度与 `alpha == 1.0` 不透明规则、R1 材质真值表优先级，并静态扫描全部 `crates/*/src/**/*.rs` 强制执行 DirectWrite 双字重（仅 `400`/`600`，禁用 `FontWeight::MEDIUM`）、单源 `theme.rs` 颜色约束、禁用 `.dropdown_menu(` 与未受保护 `Tooltip::new(`、禁止标题栏 `.cached(`、禁止 `mosaic-nsh` 中 `.style_when(..., PointerEvents::None)` 以及禁用桌面命令按钮 `.cursor_pointer()`。
3. **Seam 3 — 无头 GPUI 回归与 Windows 双轨实机 QA（`#[gpui_kit::test]` + Track A/B）**：在 `just ci` 中无头运行覆盖遮罩拦截/分层 `Escape`/标题栏焦点恢复、侧栏 `0px` 折叠恢复与 `Ctrl+B`、`900×600` 与 `1280×800` 工具栏零溢出降级、`Space` 抓手焦点与失焦安全、`PageNav` `Escape` 取消草稿防误跳、全局导出锁及窗口关闭守卫的完整桌面回归；真机交付遵循 Design Atlas Windows 双轨协议（**Track A** 非激活捕获 + `UIAutomationClient` 125%/150% DPI 与不透明回退；**Track B** 前台无遮挡 DWM 回读、标题栏 Mica 采样、Snap Layouts `WM_NCHITTEST`、24 MP 实测与 PresentMon 60s 空闲 `<= 1` 帧预算）。

## 许可

[MIT License](LICENSE)
