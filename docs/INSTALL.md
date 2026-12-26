# 版本安装（Fabric Installer 风格：选版本 → 复制 → 注入）

`horizon-loader` 的安装流程对齐原版 Fabric Installer 的客户端安装：**选择一个 Minecraft 版本文件夹 →
把它复制成一个新版本 → 向新版本注入加载器**，原版本目录不会被修改。

## 用法

```bash
# 1) 先看这个 .minecraft 里有哪些可选版本
horizon-loader versions <version-dir | versions-dir | minecraft-dir>

# 2) 选一个版本安装（<path> 可以是版本文件夹 / versions/ 目录 / .minecraft 根目录）
horizon-loader install <path> --version 1.21.1 \
  [--name horizon-loader-0.1.0-1.21.1] \
  [--loader-version 0.1.0] \
  [--loader-jar /path/to/loader.jar] \
  [--no-profile] [--force] [--dry-run]
```

- 传**版本文件夹**（如 `.minecraft/versions/1.21.1`）时不用 `--version`，会自动识别版本 id；
- 传 `versions/` 或 `.minecraft` 根目录时必须用 `--version` 选择，选错/没选会列出可用版本；
- 新版本 id 默认是 `horizon-loader-<loader-version>-<原版本>`（对应 Fabric 的 `fabric-loader-<ver>-<mcver>`），可用 `--name` 自定义；
- 目标文件夹已存在会报错（`TargetExists`），`--force` 才覆盖；`--dry-run` 只打印计划不写盘。

## 原生窗口界面

```bash
horizon-loader gui [<path>]
```

打开一个真正的桌面窗口（Rust egui/eframe，不套 Web、不需要浏览器），流程与 Fabric Installer 一致：

1. **选择目录**：输入框填 `.minecraft` / `versions/` / 某个版本文件夹，或点「浏览…」在窗口内的文件夹选择器里逐级点选
   （会提示「检测到 Minecraft 目录 / versions 目录 / 版本文件夹」），点「选择当前文件夹」自动加载版本；
   在路径框里按回车等同于点「加载版本」。
2. **选择版本**：列出目录里的版本（显示 `[已注入加载器 / 有 jar]` 标记与路径），点选一个。
3. **安装选项**：新版本名称（自动填 `horizon-loader-<加载器版本>-<所选版本>`，可改；手动改过后不再自动覆盖）、
   加载器版本、加载器 jar（可选）、是否写 `launcher_profiles.json`、是否覆盖已存在版本。
4. **仅预览（不写入）/ 开始安装**：结果区显示所选版本、新版本 id、创建目录、重命名的 jar、注入字段、加载器 jar、
   启动配置、复制的文件列表与警告；安装成功后自动刷新版本列表并保留当前选中。

窗口顶部还有第二个标签页 **「Fabric 模组检查」**：输入/浏览选择 Fabric 模组目录或单个 jar，点「开始检查」后列出发现结果
（`data-only (native)` / `requires-jvm`、配方/标签/mixin/语言统计、缺入口点类与坏 JSON 警告、加载顺序、标签合并）；
勾选「同时用内存宿主跑一遍加载器生命周期（不写盘、不改文件）」时还会用 `RecordingHost` + `EventBus` 跑一遍
`fabric::run_fabric` 并显示汇总（数据模组初始化数、被跳过的 JVM 模组、宿主暂存配方数、被资源条件跳过的配方数及原因）。

中文字体会自动从系统字体里找一份（Linux 的 DroidSansFallback / Noto Sans CJK、Windows 的微软雅黑 / 黑体、
macOS 的苹方等），找不到时界面仍可用但中文可能显示为方框。

纯逻辑（状态加载/选版本/预览/安装/目录浏览/结果文本）都在 `window.rs` 的 `LauncherState` 等结构里，由 CI 里的单元测试覆盖；
绘制部分只依赖 `eframe`。

## 安装做了什么

1. **选择并校验版本**：在 `versions/<version>/` 找到版本 json（`<version>.json` 或带 `id` 的 json）。
2. **复制一份新的**到 `versions/<new-id>/`：
   - `<version>.jar` 复制并重命名为 `<new-id>.jar`；
   - 其余文件（`natives/` 等）原样复制；
   - 原 `<version>.json` 不复制（换成注入后的 json）。
3. **注入 `<new-id>.json`**（与 Fabric 的版本 json 同构）：

| 字段 | 注入内容 |
|---|---|
| `id` | `<new-id>` |
| `inheritsFrom` | 原版本 id（即使原版本自己还有 `inheritsFrom` 也指向选择的版本） |
| `mainClass` | `org.horizon.loader.launch.Main`（对应 Fabric 的 `net.fabricmc.loader.impl.launch.knot.KnotClient`） |
| `libraries` | 仅加载器库：`org.horizon:horizon-loader:<loader-version>`（父版本库通过 `inheritsFrom` 合并，不重复写） |
| `arguments.jvm` | 追加 `-Dhorizon.loader.version=<ver>`、`-DFabricMcEmu=net.minecraft.client.main.Main`（保留原 JVM 参数） |
| `arguments.game` | 保留原游戏参数（旧版本没有 `arguments` 时补空数组） |
| `time` | 安装时的 UTC ISO8601 时间 |
| `horizonLoader` | `{ loaderVersion, inheritsFrom, originalMainClass }`，便于排查 |

4. **加载器 jar（可选）**：`--loader-jar <path>` 会把 jar 复制到
   `libraries/org/horizon/horizon-loader/<loader-version>/horizon-loader-<loader-version>.jar`。
5. **启动配置（默认开）**：Minecraft 根目录存在 `launcher_profiles.json` 时，往 `profiles` 里写入
   `<new-id>` 配置（`name` / `type: custom` / `lastVersionId` / `created` / `lastUsed` / `horizonLoaderVersion`），
   保留原有配置与 `selectedProfile`、不改变默认选中项；`--no-profile` 可关闭。文件不存在只记 warning。

## 示例输出

```
selected version: 1.21.1 (/home/me/.minecraft/versions/1.21.1)
new version id: horizon-loader-0.1.0-1.21.1
created /home/me/.minecraft/versions/horizon-loader-0.1.0-1.21.1 (4 file(s))
  + 1.21.1.jar -> horizon-loader-0.1.0-1.21.1.jar
  + natives/liblwjgl.so
  + horizon-loader-0.1.0-1.21.1.json
renamed jar: 1.21.1.jar -> horizon-loader-0.1.0-1.21.1.jar
injected: id, inheritsFrom, mainClass, libraries, arguments.jvm, time, horizonLoader
added launcher profile 'horizon-loader-0.1.0-1.21.1' in .../launcher_profiles.json
install ok
```

## 还没做的

- 目前注入的是**版本描述 + 库条目**（与原版 Fabric Installer 的结构一致）；`org.horizon.loader.launch.Main`
  对应的 JVM 启动 jar 需要单独提供（`--loader-jar` 或从库仓库获取），仓库里的 Rust `horizon-loader` 是加载器工具本身，不是 JVM jar。
- 没有做 Fabric Installer 的联网下载（Fabric maven 上的 loader jar、intermediary mappings 等）；不修改 `selectedProfile`。
- 不做版本兼容性判断（例如拦截不支持的 MC 版本），完全按选择的版本来。
- GUI 是原生桌面窗口（eframe），没有拖拽文件、在线安装列表；无中文字体的极简系统上中文可能显示为方框。