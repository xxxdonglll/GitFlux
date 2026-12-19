# 内部模块接入

## 运行示例

在工程根目录运行 `cargo run --release -p gitflux --features diagnostics -- .`，打开「工具 → 仓库统计」或按 Ctrl+Shift+K。去掉 `--features diagnostics` 后入口消失。示例只读取当前已加载的数据，不遍历整个仓库。

1. 参考 [stats](../../features/stats/src/lib.rs) 新建内部 crate，只依赖 [extension-api](../../crates/extension-api/src/lib.rs)。
2. 实现 `ReadPanel::text`。每次绘制只借用 `Snapshot`，不在渲染回调内执行 Git 或磁盘 I/O。面板实例随弹窗关闭释放。
3. 调用 `Registry::register_panel`，为入口命令和面板指定相同且唯一的 ID。重复命令、快捷键或面板会导致注册整体失败。
4. 在桌面端 Cargo 清单声明可选依赖和 feature，在 `Desktop::new` 的装配处调用模块注册函数。用 `cargo test -p extension-api` 验证冲突与资源释放。

这套接口支持进程内只读文字面板。它不提供第三方代码沙箱。写入型命令需要在桌面端显式映射到 `git_model::Action`，再交由 `Repository::execute` 串行执行。

## 新增功能如何接入

以“仓库统计”面板为例，检验新增模块需要修改哪些代码。下列名称用于说明接口分工，统计面板本身不列入首版功能清单。

| 模块 | 负责的工作 | 与其他模块的约定 |
| --- | --- | --- |
| `desktop` | 组装内置模块，显示菜单和面板 | 统一注册命令与快捷键，发现重复标识时给出错误 |
| `extension-api` | 定义模块可以注册的内容和调用的服务 | 提供仓库标识、历史查询和取消请求等接口，隐藏窗口句柄及缓存实现 |
| `features/stats` | 声明“仓库统计”命令与面板，按需统计提交 | 打开面板后请求数据，关闭面板时取消请求 |
| `git-history` | 查询指定仓库的提交，复用已有历史数据 | 分批返回结果，标明仓库和查询版本，避免切换仓库后混入旧数据 |

建议用一个测试模块验证扩展方式。添加模块只需实现接口并加入应用的模块清单，现有文件状态、历史图和差异视图无需改动。未来引入独立插件时，再确定运行环境、权限和版本兼容规则。
