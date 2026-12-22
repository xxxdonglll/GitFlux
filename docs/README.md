# GitFlux 开发手册

0.3.0 之后保留已有能力，新增功能以 [GitHub Desktop](https://docs.github.com/zh/desktop) 的日常流程为参照。保留功能沿用 Sourcetree for Windows 3.4.33 简体中文版的默认布局。首发 Windows，保留跨平台边界。用户数据和项目仓库不属于安装包。

- [下载 GitFlux](../README.md) · [从源码构建](#从源码构建) · [Build from source](#build-from-source) · [操作指南](guide.md)
- [语言资源和模块配置](architecture/configuration.md)
- [自动更新与签名](architecture/auto-update.md) · [Windows 发行检查](release/README.md) · [0.19.2 优化前后对比](performance/preview-0191/README.md) · [历次报告](performance/README.md)
- [AI 模块实现与本地验证](architecture/ai.md) · [ChatGPT 订阅接入](architecture/ai.md#9-chatgpt-订阅接入) · [使用 AI 助手](guide.md#使用-ai-助手)
- [0.14.3 逐次撤销本地提交与操作验证](parity/v0143.md)
- [0.14.2 文件状态工具栏与双视图切换](parity/v0142.md)
- [0.14.1 双栏列表、勾选与批量暂存](parity/v0141.md)
- [0.14.1 大型列表全选、筛选与刷新性能](performance/v0141/README.md)
- [0.14.0 合并文件清单、目录勾选和差异标签](parity/v0140.md)
- [0.14.0 大型文件列表、刷新和差异性能](performance/v0140/README.md)
- [0.13.1 全局主题与一体化标题栏](parity/v0131.md)
- [0.13.1 七项复测与深浅主题滚动对照](performance/v0131/README.md)
- [0.13.0 拉取变基保护、键盘与中文输入回归](parity/v0130.md)
- [0.13.0 七项性能验收和双版本对照](performance/v0130/README.md)
- [0.12.0 简体中文布局、键盘与缩放回归](parity/v0120.md)
- [0.12.0 工作区、历史和桌面测量](performance/v0120/README.md)
- [0.11.0 分支目录、忽略、变基与特殊文件验收](parity/v0110.md)
- [0.11.0 大型仓库与百万提交回归](performance/v0110/README.md)
- [0.10.0 第二轮布局与缩放](parity/v0100-r2.md)
- [0.10.0 第二轮七项性能与版本轮换](performance/v0100-r2/README.md)
- [0.10.0 保留功能回归与界面截图](parity/v0100.md)
- [0.10.0 七项目标与性能对照](performance/v0100/README.md)
- [0.9.0 大文件、子模块、设置与外部工具](parity/v090.md)
- [0.9.0 资源导入与大型仓库复测](performance/v090/README.md)
- [0.7.0 远端同步与中断恢复](parity/v070.md)
- [0.7.0 大型仓库与桌面复测](performance/v070/README.md)
- [0.6.0 历史、搜索与追溯验收](parity/v060.md)
- [0.6.0 大型仓库状态与历史性能复测](performance/v060/README.md)
- [0.5.0 分支、冲突与历史操作验收](parity/v050.md)
- [0.5.0 性能复测与原始记录](performance/v050/README.md)
- [0.4.0 功能对照和缺口](parity/v040.md)
- [0.4.0 性能复测与原始记录](performance/v040/README.md)
- [0.3.0 功能对照和缺口](parity/v030.md)
- [0.3.0 性能复测与原始记录](performance/v030/README.md)
- [0.2.0 功能对照和缺口](parity/v020.md)
- [0.2.0 性能复测与原始记录](performance/v020/README.md)
- [0.1.0 预览范围](parity/preview.md)
- [首次性能记录](performance/preview/README.md)
- [工程结构和模块职责](architecture/README.md)
- [已选方案和复查条件](architecture/decisions/README.md)
- [Git 读写与数据一致性](architecture/git.md)
- [扩展接口与模块接入](extensions/README.md)
- [参照版本和界面验收](parity/README.md)
- [性能基准和测试口径](performance/README.md)
- [功能取舍、版本路线图与保留里程碑的验收条件](milestones.md)
- [Windows 发布检查表](release/README.md)

改动模块职责时更新架构说明，修改功能时同步更新操作清单与测试。性能报告应标出机器和样本。后续范围以[开发计划](milestones.md)为准。各版报告保留当时的进度与设想，实际可用范围以根目录说明及验收记录为准。

## 从源码构建

Windows x64 需要 Rust stable MSVC、Visual Studio C++ 构建工具、Windows SDK 和 Git for Windows。以下命令使用 PowerShell 7。

```powershell
git clone https://github.com/xxxdonglll/GitFlux.git
cd GitFlux
cargo run --release --locked -p gitflux
```

Windows x64 构建会从 Python 官方站点和 PyPI 下载固定版本的嵌入式 Python、openpyxl 与 et-xmlfile，按 [runtime.ps1](../crates/conflict-python/runtime.ps1) 校验 SHA-256。离线环境可设置 `GITFLUX_RUNTIME_CACHE`，指向已准备好 `python.zip`、`openpyxl.whl` 和 `et_xmlfile.whl` 的目录。运行时无须再次下载。

运行 `./tools/verify.ps1` 检查格式、执行 Clippy、测试和发布构建。源码构建不会自动替换开发程序。打开仓库可能触发本机钩子、过滤器和凭据助手，建议先用[独立示例仓库](guide.md)验证。

## Build from source

On Windows x64, install stable Rust with the MSVC toolchain, Visual Studio C++ Build Tools, the Windows SDK and Git for Windows. From the repository root in PowerShell 7, run `cargo run --release --locked -p gitflux`. Use `./tools/verify.ps1` for formatting checks, Clippy, workspace tests and a release build.

For an offline build, point `GITFLUX_RUNTIME_CACHE` at the three pinned archives named in [runtime.ps1](../crates/conflict-python/runtime.ps1). Otherwise the build fetches and verifies the embedded Python and Excel packages.

Source builds do not replace themselves through the updater. Opening a repository may run Git hooks, filters and credential helpers. Use a trusted repository for testing.

## 反馈与许可

[反馈问题](https://github.com/xxxdonglll/GitFlux/issues)时请附上复现步骤、Windows 版本、Git 版本和应用版本，并移除私有地址、文件内容与凭据。GitFlux 自有代码使用 [MIT 许可证](../LICENSE)。依赖和第三方素材保留各自的许可，发行包中的 `THIRD-PARTY.txt` 提供依赖声明及源码链接。
