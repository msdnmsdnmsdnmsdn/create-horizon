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