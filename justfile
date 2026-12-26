# Mosaic 常用开发与验证命令（GPUI Kit + Embedded Pure-Rust NSH Workspace）
# 在仓库根目录执行 `just` 或 `just help` 查看分组说明。

# Windows 登录 PATH 通常没有 sh.exe（Git 只把 git.exe 放进 PATH）。
# 只覆盖 Windows；macOS 和 Linux 继续用 just 默认的 sh -cu。
[windows]
set shell := ["cmd.exe", "/c"]

# 默认显示分组帮助
[private]
default: help

# 显示分组命令帮助与说明
[group('help')]
help:
    @just --list --unsorted

# 检查并按需部署 PDFium，启动 GPUI 桌面界面（debug 模式）
[group('dev')]
dev *args:
    cargo run --frozen -p mosaic-app -- {{args}}

# 检查并按需部署 PDFium，以 release 模式启动 GPUI 桌面界面
[group('dev')]
dev-release *args:
    cargo run --frozen --release -p mosaic-app -- {{args}}

# 编译检查整个 Cargo workspace
[group('dev')]
check:
    cargo check --workspace --all-targets

# 格式化全部 Rust 代码
[group('quality')]
fmt:
    cargo fmt --all

# 检查 Rust 代码格式
[group('quality')]
fmt-check:
    cargo fmt --all -- --check

# 运行 Clippy，警告视为错误
[group('quality')]
clippy:
    cargo clippy --workspace --all-targets -- -D warnings

# 运行全部 Rust 单元测试、对比度测试与样式守卫测试
[group('quality')]
test: fetch-pdfium
    python -B scripts/test_fetch_pdfium.py
    python -B scripts/test_bench_brush.py
    python -B scripts/test_brush_display.py
    cargo test --frozen --workspace

# 提交前全量质量门禁（fmt-check + clippy + test）
[group('quality')]
ci: fmt-check clippy test

# 离线校验并部署仓库内置的 PDFium 动态库和许可声明
[group('build')]
fetch-pdfium *args:
    python scripts/fetch_pdfium.py {{args}}

# 离线构建 release 桌面程序（含同目录 PDFium 及许可声明）
[group('build')]
build:
    cargo build --frozen --release -p mosaic-app

# 校验 PixelMark 源图、检查器和已构建的 debug / release 可执行文件
[group('quality')]
check-pixelmark:
    cargo test --locked -p mosaic-core --test pixel_mark
    python -B scripts/test_pixelmark.py
    python -B scripts/check_pixelmark.py

# 构建并校验 Windows NSIS（简体中文向导）与 MSI 安装包（内置锁定版本 pdfium.dll）
[group('package')]
package *args:
    python scripts/package_windows.py {{args}}

# 仅构建并校验 Windows NSIS（简体中文向导）安装包
[group('package')]
package-nsis *args:
    python scripts/package_windows.py --formats nsis {{args}}

# 仅构建并校验 Windows MSI（WiX zh-CN）安装包
[group('package')]
package-msi *args:
    python scripts/package_windows.py --formats msi {{args}}

# 运行可复现的 24 MP 脏区性能/内存与 5 页 PDF 基准测试（release 模式）
[group('bench')]
bench-24mp: fetch-pdfium
    cargo test --release -p mosaic-core --test perf_24mp -- --nocapture

# 回放连续画笔：headless、capture 或 compare <基线摘要> <候选摘要>
[group('bench')]
bench-brush mode baseline="" candidate="":
    python -B scripts/bench_brush.py "{{mode}}" {{ if baseline != "" { '"' + baseline + '"' } else { "" } }} {{ if candidate != "" { '"' + candidate + '"' } else { "" } }}

# 校验 gpui-fast 仅存在单一版本实例
[group('build')]
tree-gpui:
    cargo tree -i gpui-fast
