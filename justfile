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

# 启动 GPUI 桌面界面（debug 模式）
[group('dev')]
dev *args:
    cargo run -p mosaic-app -- {{args}}

# 以 release 模式启动 GPUI 桌面界面
[group('dev')]
dev-release *args:
    cargo run --release -p mosaic-app -- {{args}}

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
test:
    cargo test --workspace

# 提交前全量质量门禁（fmt-check + clippy + test）
[group('quality')]
ci: fmt-check clippy test

# 下载、校验 SHA-256 并部署版本锁定的 PDFium 动态库（不依赖系统 PATH）
[group('build')]
fetch-pdfium *args:
    python scripts/fetch_pdfium.py {{args}}

# 构建 release 桌面可执行文件
[group('build')]
build:
    cargo build --release -p mosaic-app

# 校验 gpui-fast 仅存在单一版本实例
[group('build')]
tree-gpui:
    cargo tree -i gpui-fast
