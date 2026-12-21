# 语言资源和模块配置

## 添加或维护一种语言

界面和 AI 输出都使用 [语言清单](../../crates/i18n/locales/languages.json)。偏好设置中的 `language` 和 `ai_language` 分别保存两种选择。缺少字段或无法识别的语言代码会回退到中文。请将中文保留在清单首位，并保持已发布的代码稳定。

1. 在清单末尾增加语言。填写 Rust 枚举名 `variant`、本地名称 `name`、持久化代码 `code` 和兼容别名 `alias`。按实际字体检查菜单项宽度 `menu_width` 和右键菜单宽度 `context_width`，单位为逻辑像素。
2. 在同一目录复制 [zh-CN.json](../../crates/i18n/locales/zh-CN.json) 为 `<code>.json`。参考 [en.json](../../crates/i18n/locales/en.json) 翻译所有条目。保留命名占位符、位置参数顺序、格式修饰符、显式空格和换行。AI 提示词中的 JSON 字段名和响应结构属于协议。
3. 运行 `cargo test -p i18n --locked`。构建脚本按中文资源检查键集合、空译文和格式参数。语言数据直接编入二进制文件，安装包不需要新增文件。发布前检查最小窗口、下拉列表、长菜单、对话框和中止设置后的显示。

在渲染时使用 `i18n::ui()` 读取静态文本，使用 `i18n::fmt!` 插入参数。静态命令表使用 `i18n::id`，显示时通过 `i18n::localize` 解析。命令 ID、仓库内容、路径、Git 原始输出和用户输入保留原文。

AI 任务启动时捕获已保存的输出语言。工作线程通过 `i18n::with_output` 为本次任务设置语言，分段摘要、冲突处理和结果说明共用这一选择。任务中展示的界面错误仍使用界面语言。已有提交和草稿不会因切换语言被重新翻译。

## 配置归属

| 模块 | 维护位置 | 拆分依据 |
| --- | --- | --- |
| 桌面窗口 | `apps/desktop/src/layout.rs`、`refresh.rs` | 布局尺寸与筛选延时、文件监听、异步列表阈值分别调整。颜色和字体继续沿用主题设置。 |
| 全局偏好 | `crates/platform/src/limits.rs` | 字体边界和自动获取上限由设置校验、调度及界面共用。配置键和凭据标识保持兼容。 |
| Git 命令与数据 | `crates/git-cli/src/limits.rs`、`crates/git-model/src/limits.rs` | 输出字节上限、历史分页和变基预览各自管理。历史分页与文件异步阈值即使数值相同也独立变化。Git 参数和退出码保留在命令实现。 |
| AI 连接 | `crates/ai-core/src/limits.rs`、`crates/ai-chatgpt/src/config.rs` | 共享连接和响应限制，单独管理登录、回调和流式生成超时。服务商的模型名、字段和凭据规则随各自协议维护。 |
| AI 任务 | `features/ai/src/limits.rs`、`crates/repo-session/src/assistant/limits.rs` | 区分提示分段、请求上限与仓库文件、上下文读取、本地验证的资源限制。 |
| 启动器和更新 | `features/updates/src/config.rs`、`crates/update-core/src/lib.rs` | 下载超时和缓冲区可单独调整。签名、清单、文件名、包大小和版本校验按现有安装协议维护。Windows 向导从内嵌资源读取文案。 |
| 工具和发布 | `tools/`、`packaging/windows/`、`.github/workflows/` | 基准样本、验收脚本坐标、构建平台和发布流程由对应脚本管理。打包脚本从 Cargo 元数据读取版本，不引入运行时配置依赖。 |

## 验证

在 Windows 下运行 `./tools/verify.ps1 -Offline` 检查格式、Clippy、工作区测试和发布构建。离线执行需要本地已缓存依赖。

以下测试需在支持 1200 × 800 窗口、缩放 100% 的桌面依次运行。每次使用独立的临时仓库和偏好文件，截图及计时记录保存在 `target` 下。

```powershell
./tools/check-languages.ps1 -Executable ./target/release/gitflux.exe
./tools/check-pending.ps1 -Executable ./target/release/gitflux.exe
./tools/check-pending.ps1 -Executable ./target/release/gitflux.exe -Large
```

语言测试覆盖即时预览、取消、Esc、关闭、保存失败后重试、重启和中英文的四种组合。暂存测试同时核对 Git 索引和窗口中的列表。大仓库用例在 2,005 个变更路径中暂存一个区块，检查写入期间是否清空列表、清空差异或重建工具栏。
