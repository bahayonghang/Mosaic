# Mosaic

Mosaic 是一个 Windows 桌面工具，用来给图片和 PDF 打马赛克。编辑后导出到新文件，不会覆盖原文件。

> 当前分支（`feat/gpui-nsh-migration`）正在执行从 Tauri 2 迁移至 **GPUI Kit (`gpui-fast`) 宿主壳 + 纯 Rust NSH (`nsh-platform-gpui`)** 的纯 Rust 重写（见父 Spec [#1](https://github.com/bahayonghang/Mosaic/issues/1)、[DESIGN.md](DESIGN.md)、[GLOSSARY.md](GLOSSARY.md) 与 [docs/adr/](docs/adr/)）。

## 技术栈

- **Host Shell**：`gpui-kit`（`gpui-fast` 后端）负责 Windows 窗口壳、32px 自定义标题栏（保留 Win11 Snap Layouts）、Mica/Opaque 分层材质与高性能打码画布
- **Embedded NSH Surfaces**：纯 Rust `nsh-platform-gpui`（关闭 QuickJS）+ 自有窄 UI 封装层（`crates/mosaic-nsh`）承载空状态、侧栏、设置页与关于面板
- **Core**：纯 Rust 无头核心（`crates/mosaic-core`）负责单源 `style:native-glass (terracotta)` 主题令牌、R1 材质决策、对比度门禁与后续马赛克/导入导出核心

## 环境

- Windows 10 及以上（Windows 11 `>= 22621` 支持 Mica，Windows 10 自动降级为 Opaque）
- [Rust](https://www.rust-lang.org/tools/install) `>= 1.100`（仓库内由 `rust-toolchain.toml` 自动选定；Windows 需 MSVC 构建工具）
- [just](https://github.com/casey/just)（可选；无 `just` 时可直接执行对应 `cargo` 命令）

## 开发与验证命令

在仓库根目录执行 `just` 或 `just help` 查看分组说明：

| 命令 | 作用 | 等价命令 |
| --- | --- | --- |
| `just help` | 显示中文分组帮助 | `just` |
| `just dev` | 启动 GPUI 桌面界面（debug） | `cargo run -p mosaic-app` |
| `just dev-release` | 以 release 模式启动 GPUI 桌面界面 | `cargo run --release -p mosaic-app` |
| `just check` | 快速编译检查整个 workspace | `cargo check --workspace --all-targets` |
| `just fmt` | 格式化全部 Rust 代码 | `cargo fmt --all` |
| `just fmt-check` | 检查代码格式 | `cargo fmt --all -- --check` |
| `just clippy` | 运行 Clippy（警告视为错误） | `cargo clippy --workspace --all-targets -- -D warnings` |
| `just test` | 运行全部 Rust 单元、对比度与样式守卫测试 | `cargo test --workspace` |
| `just ci` | 提交前全量质量门禁 | `fmt-check` + `clippy` + `test` |
| `just build` | 构建 release 桌面可执行文件 | `cargo build --release -p mosaic-app` |
| `just tree-gpui` | 校验 `gpui-fast` 仅解析出单一版本实例 | `cargo tree -i gpui-fast` |

## 目录

```text
crates/mosaic-core/   无头领域核心、Design Atlas 单源主题令牌与 Windows R1 材质表
crates/mosaic-nsh/    纯 Rust NSH 共享窄 UI 封装层与嵌入式业务面板
crates/mosaic-app/    GPUI Kit 宿主壳、标题栏、嵌入 AppView 与静态样式守卫
assets/icons/         应用图标资源
docs/adr/             架构决策记录（ADR-0001 ~ ADR-0003）
DESIGN.md             Design Atlas style:native-glass (terracotta) 视觉契约
GLOSSARY.md           项目统一领域词表
justfile              开发、门禁与构建命令
```

## 许可

[MIT License](LICENSE)
