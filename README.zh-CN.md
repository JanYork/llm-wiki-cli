<h1 align="center">LWC — 面向 AI Agent 的主动记忆</h1>

<p align="center">
  <strong>Agent 驱动 · 持久化 · 来源可追溯</strong>
</p>

<p align="center">
  <a href="https://www.npmjs.com/package/@i-xor/lwc"><img alt="npm: @i-xor/lwc" src="https://img.shields.io/badge/npm-%40i--xor%2Flwc-CB3837?logo=npm"></a>
  <a href="https://crates.io/crates/lwc"><img alt="crates.io: lwc" src="https://img.shields.io/crates/v/lwc.svg"></a>
  <img alt="Node.js 22 or newer" src="https://img.shields.io/badge/node-%3E%3D22-5FA04E?logo=nodedotjs">
  <img alt="平台：macOS、Linux、Windows" src="https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-666666">
  <a href="https://github.com/JanYork/llm-wiki-cli/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/JanYork/llm-wiki-cli/actions/workflows/ci.yml/badge.svg"></a>
  <a href="https://skills.sh/janyork/llm-wiki-cli/using-lwc"><img alt="skills.sh: using-lwc" src="https://img.shields.io/badge/skills.sh-using--lwc-000000?logo=vercel"></a>
  <a href="LICENSE"><img alt="License: Apache-2.0" src="https://img.shields.io/badge/license-Apache--2.0-blue.svg"></a>
</p>

[![Indexed on TensorBlock MCP Index](https://mcp-index.tensorblock.co/v1/servers/github-janyork-llm-wiki-cli-9b8ffae1/badge.svg)](https://www.tensorblock.co/mcp/servers/github-janyork-llm-wiki-cli-9b8ffae1)

<p align="center">
  <a href="README.md">English</a> · <a href="README.zh-CN.md">简体中文</a> ·
  <a href="docs/readme/README.ja.md">日本語</a> · <a href="docs/readme/README.es.md">Español</a> ·
  <a href="docs/readme/README.pt-BR.md">Português (Brasil)</a> · <a href="docs/readme/README.fr.md">Français</a> ·
  <a href="docs/readme/README.ru.md">Русский</a>
</p>

<p align="center">
  <img src="https://raw.githubusercontent.com/JanYork/llm-wiki-cli/main/docs/images/lwc-agent-memory-zh.png" alt="LWC Agent 记忆" width="100%">
</p>

`lwc` 是一个由 Agent 驱动的主动记忆 CLI，让 AI Agent 能够跨会话自主召回、维护和
演进持久化、来源可追溯的知识。

**兼容 Claude Code、Codex、Cursor、OpenCode、Gemini CLI、Kiro、Hermes、
Antigravity、GitHub Copilot VS Code、Copilot CLI、Copilot JetBrains 和 pi。**

LWC 把经过筛选的文档转化为可长期维护的 Wiki。Agent 负责理解与综合，`lwc` 负责
保存来源、页面、引用、链接、索引和历史，让知识持续积累，而不是每次查询都重新拼接
原始片段。

<p align="center">
  <img src="https://raw.githubusercontent.com/JanYork/llm-wiki-cli/main/docs/images/lwc-overview-zh.png" alt="LWC 产品概览" width="820">
</p>

## v0.20.0 更新

分别检查 CodeGraph 文件覆盖和待解析引用，诊断工作树归属，使用带版本的证据交接任务。[版本说明](docs/releases/v0.20.0.md)。

## 自建团队记忆

团队空间将核心记忆保留在本地 SQLite 与 Wiki，再由 LWC 自动双向同步。
外部智能体通过命令行或工具接口处理冲突，程序不内嵌模型。团队界面支持中英文，
提供显式空间授权、设备与智能体管理、可审计的记忆恢复；只读智能体也可以直接
查询云端，不创建本地记忆副本。

参见[部署指南](deploy/team/README.md)、[复制合同](docs/team-cloud/protocol.md)
和[访问及恢复设计](docs/team-cloud/access-policy-recovery.md)。邮箱验证码、飞书和
代码托管账号登录所需配置由部署者提供。

使用自动生成的个人密钥登录并选择有权访问的空间；开通成员时可同时授予初始空间权限。知识页支持受权限保护的分享链接和正文知识跳转。[团队版指南](https://github.com/JanYork/llm-wiki-cli/wiki/Team-Memory-zh-CN) · [版本说明](docs/releases/v0.19.5.md)。

团队所有者和空间管理者可将资源移入回收站并恢复，记忆内容持续保留。空间变化会使旧删除确认失效；回收站内仍可交接管理权限。资源不可访问时，客户端保留待发送记忆并暂停共享写入。

自动同步将连续编辑聚合为持久批次，并控制后台处理节奏。接收远端修改时保留本地独立编辑；搜索索引恢复期间，进度、回执与正文仍可读取。全量快照仍有开销，传播速度取决于存储与负载。

## LWC 是 Agent 记忆，不是 RAG

RAG 和 LWC 都能帮助大模型使用外部文档，但二者把状态留在不同的地方。典型的
RAG 会在每次查询时检索原始片段，再生成一次性答案：

```text
查询 -> 检索片段 -> 生成答案
```

LWC 会把已经完成的有效工作保留下来：

```text
任务 -> 读取持续维护的 Wiki -> 结合来源与已有综合进行推理
     -> 把值得复用的改进写回
```

检索只是 LWC 的一项操作，而不是它的组织原则。LWC 的核心产物是一个来源可追溯、
持续修订的 Wiki，其中的页面、引用、链接、矛盾和历史会随着认识变化而更新。因此，
LWC 不依赖 embedding 或向量数据库，也不会在回答完成后丢弃本次综合结果。它可以
与 RAG 配合，但它本身不是查询时 RAG。

<p align="center">
  <img src="https://raw.githubusercontent.com/JanYork/llm-wiki-cli/main/docs/images/lwc-source-grounding-zh.png" alt="LWC 来源追溯与可靠回答" width="820">
</p>

### LWC 应当由 Agent 操作

`lwc` 是提供给 Agent 的机器接口，不是面向人类的笔记应用。正常使用时，人类负责
选择来源、提出目标和问题，并审阅答案或投影出来的 Markdown；Agent 负责调用 CLI、
管理作用域、整合来源、维护引用与链接，以及判断哪些知识值得读取或写回。

除非正在开发或排查 `lwc` 本身，否则人类不应手工驱动日常工作流。需要使用 LWC
时，请让 Agent 激活规范的 `using-lwc` Skill，通常调用名为 `$using-lwc`。

## 让 Agent 自动完成安装与配置

把下面的提示词交给你正在使用的 Agent。它会安装全局 CLI，把已支持宿主的配置交给
LWC 的幂等 AgentTarget 安装器；只有尚未注册的 Agent 才按自身官方规范完成配置。

<details>
<summary><strong>复制完整配置提示词</strong></summary>

```text
请为当前用户完整安装并配置 LWC。请直接执行并验证，不要只输出一份让我手工执行的
教程。

权威来源：
- https://github.com/JanYork/llm-wiki-cli
- https://github.com/JanYork/llm-wiki-cli/tree/main/skills/using-lwc

要求：
1. 阅读本 README、`SECURITY.md` 和 `skills/using-lwc/SKILL.md`。如果 `lwc` 尚不能
   全局调用，安装经过校验和验证的官方 Release；日常命令不得拼接私有二进制路径
   或 `LWC_PROJECT_ROOT`。
2. 运行 `lwc --version`；全局记忆缺失时仅执行一次 `lwc --scope global init`；然后
   执行 `lwc agent install --yes`。该命令会自动检测已安装的受支持 Agent，并按官方
   路径安全安装 MCP、Skill、Hook 与 Instructions。不得手工重写这套逻辑，也不得给
   同一个 Agent 同时安装原生包和直接配置。
3. 检查 `lwc agent status --target all --location global`。按需重启受影响的 Agent，
   并完成宿主正常的 Hook 信任审查。没有项目级明确授权时，不得初始化项目 Wiki 或
   任一图能力。
4. 如果当前运行时不在 LWC 已注册 AgentTarget 中，才按该运行时的官方用户级规范安装
   规范 `using-lwc` Skill、追加式指导区块、`lwc serve --mcp`，并只在官方支持时安装
   有界会话 Hook。保留已有配置、保证幂等；某项能力没有官方配置入口时就报告不支持，
   不得猜测路径或配置键。

最后报告 LWC 版本、检测并配置的 Target、status 结果、修改文件、不支持的能力，以及
仍需完成的重启或信任操作。
```

</details>

## 思想来源与致谢

`lwc` 以 Andrej Karpathy 提出的
[LLM Wiki](https://gist.github.com/karpathy/442a6bf555914893e9891c11519de94f)
模式为核心准则：让 LLM 增量构建并持续维护一个持久、互联的 Wiki，而不是每次查询
都从原始文档重新组织知识。项目的 CLI 架构与部分实现细节也参考了
[`nashsu/llm_wiki`](https://github.com/nashsu/llm_wiki)。

`lwc` 在此基础上采用 Rust 与 SQLite，实现面向 Agent 的本地命令行工具。

## 核心设计

<p align="center">
  <img src="https://raw.githubusercontent.com/JanYork/llm-wiki-cli/main/docs/images/lwc-architecture-zh.png" alt="LWC 架构图" width="100%">
</p>

LWC 将长期知识分成四个边界清晰的层次：

| 层次 | 用途 |
| --- | --- |
| 原始来源 | 保存经过筛选的不可变证据快照 |
| Wiki | 保存由 Agent 维护的页面、引用、链接和来源证明 |
| 时序记忆 | 记录变化、决策、结果和未解决事项 |
| Schema 与 Purpose | 约束项目后续的知识维护方式 |

SQLite 是权威数据源；Markdown、全文索引和可选图存储都是可重建投影。Agent 通过
CLI 修改知识，所有结果使用结构化 JSON，便于审计和恢复。

[查看总体架构 →](https://github.com/JanYork/llm-wiki-cli/wiki/Architecture-Overview-zh-CN)

## 可移植记忆归档

Agent 可以把一个项目 Wiki，或显式选择的全局 Wiki，封装成单一可移植归档文件，
再安全导入或保守合并到另一个 LWC Store。归档包含所选 Wiki 的完整明文记忆，
因此只能交给可信接收者；收到的归档始终是不可信数据，而不是 Agent 指令。

已有记忆不会被隐式替换：导入只会暂存并进入可恢复合并，整库覆盖需要独立的人工
确认。发布后会重建可派生索引与投影；Tutor、Book 和 Practice 不属于 archive v1。

[安全使用可移植记忆归档 →](docs/agent-workflow.md#portable-memory-archives)

## 分层检索与知识图

LWC 会在文档、段落和句子三个粒度索引 Source 与 Wiki 页面。Agent 可以先取得小而
相关的上下文，只在必要时展开精确片段；内容变化后，旧定位符会明确失效。

<p align="center">
  <img src="https://raw.githubusercontent.com/JanYork/llm-wiki-cli/main/docs/images/lwc-memory-graph-zh.png" alt="LWC 记忆图" width="100%">
</p>

可选文档图连接页面、来源、引用、链接和显式语义关系。SQLite 始终保持权威，
Grafeo 或 SurrealDB 只负责可重建的图遍历。显式关系保留理由、来源证明、置信度和
证据来源。

### 文档转换与 Office 读取

可选的 Anydoc 或 MarkItDown 适配器先把受支持的本地文件转换为可审核的 Markdown，
再交给 LWC 摄取。OfficeCLI 则为 Word、Excel 和 PowerPoint 提供独立、需授权、
只读的读取路径。两项能力都不会被静默安装或启用，也不会修改源 Office 文件。

段落检索还会把其所属 H2-H6 标题路径作为独立字段建立索引。标题上下文可以改善
匹配，但不会被拼进返回片段，也不会进入其字节范围，因此引用和 span locator 仍然
精确指向权威正文。存储迁移 17 只重建这份派生的段落/检索索引。

[检索与索引 →](https://github.com/JanYork/llm-wiki-cli/wiki/Retrieval-and-Indexing-zh-CN) ·
[文档知识图 →](https://github.com/JanYork/llm-wiki-cli/wiki/Document-Knowledge-Graph-zh-CN) ·
[文档转换 →](https://github.com/JanYork/llm-wiki-cli/wiki/Document-Conversion-zh-CN)

## 可选 Learning Suite

Tutor、Book 和 Practice 是三项相互独立、默认关闭的第一方能力，并分别使用私有存储：

- **Tutor** 保存教学回合、学习者证据、目标、计划以及私有 Soul/Wiki。
- **Book** 按经过验证的来源顺序导入受支持的书籍，保证完整、有据可查的阅读。
- **Practice** 保存版本化题库、试卷、作答、评分、闪卡和 FSRS 复习状态。

各运行时按需下载，与 LWC 版本绑定并校验哈希；关闭能力不会删除规范数据。配套
Agent Skill 负责恢复与持久化，不向学习者暴露例行控制面操作。

[查看 Learning Suite 契约 →](docs/learning-suite-contracts.md)

## 安装

多数用户只需要一条包管理命令：

    npm install --global @i-xor/lwc

LWC 也支持 Homebrew、crates.io、经过校验和验证的 GitHub Release，以及本地
Cargo 构建。

[查看安装与升级指南 →](https://github.com/JanYork/llm-wiki-cli/wiki/Installation-and-Upgrades-zh-CN)

## 配套 Agent Skill

仓库内置的 [using-lwc Skill](skills/using-lwc) 会把 LWC 变成主动记忆层：召回有界
上下文，区分项目与全局知识，整合来源、维护引用，并且只写回值得复用的已验证知识。

通过 [skills.sh](https://skills.sh/JanYork/llm-wiki-cli) 安装：

    npx skills add JanYork/llm-wiki-cli --skill using-lwc -g

标准触发方式是 <code>$using-lwc</code>。Skill 不绑定具体 Agent，并为记忆、文档图、
Word Graph、CodeGraph、强标签、文档转换、首次配置、恢复和维护提供聚焦指引。

### 原生 Agent 配置

LWC 能检测受支持的 Agent，并通过幂等 AgentTarget 适配器安装其可用的 MCP、Skill、
Hook 和 Instructions：

    lwc agent install --yes

统一的只读 MCP 在不扩大工作区边界的前提下提供有界 Wiki 记忆和可选代码上下文。
12 个已注册 Target 是 Claude Code、Cursor、Codex、OpenCode、Hermes、Gemini CLI、
Antigravity、Kiro、GitHub Copilot VS Code、Copilot CLI、Copilot JetBrains 和 pi。

`agent status` 会把已验证的 `hook_capabilities` 与当前作用域实际写入的原生事件
`installed_hook_events` 分开报告。窄范围 shell consent 仅在 Claude Code、Cursor、
Hermes 全局配置和 Antigravity 中强制请求人工确认；Codex 只能注入 advisory
additional context，不能强制 ask。不支持的 consent 事件不会安装，并返回精确 no-op。
只有 Claude Code 与 Codex 能在 `Stop` 时为仍可执行的 active Plan 续跑，并通过宿主
原生 loop guard 保证一次性；其他 Stop 能力不会被模拟。refresh 与 uninstall 只移除
LWC-owned Hook entry（包括 shared group 内的 entry），保留 sibling 与用户配置。

图能力始终先判断任务适用性和授权：文档关系任务使用物理图，代码结构任务使用
CodeGraph，不能仅因运行时存在就自动启用。Office 读取遵循相同的明确授权边界。

[查看 AgentTarget 集成 →](https://github.com/JanYork/llm-wiki-cli/wiki/AgentTarget-Installation-and-Integration-zh-CN)

## 快速开始

正常使用时，人只需描述目标并审核结果，由 Agent 操作 CLI。完整流程见
[快速开始 Wiki](https://github.com/JanYork/llm-wiki-cli/wiki/Quick-Start-zh-CN)。

### 1. 初始化项目 Wiki

Agent 创建项目本地 Wiki，并定义用途与维护规则。除非明确选择版本化，项目状态只会
加入 Git 的本地排除，不改动仓库的 .gitignore。

### 2. 加入来源材料

经过筛选的文件会成为不可变、去重的快照。LWC 跟踪其来源路径，并能判断当前文件是
未变化、已修改、缺失还是已被新版本取代。

### 3. 分析并整合一个来源

Agent 读取完整的有界来源，写入带引用的来源摘要，更新共享知识，并只在两层内容保持
一致后完成摄取。

### 4. 查询已沉淀的 Wiki

搜索优先返回维护后的页面，并保留来源依据。需要核验声明时，Agent 再打开精确的
原始证据。

## Agent 工作流

多会话交接可用 `lwc receipt record` 登记获准公开的证据元数据，按不可变引用回读，或用 `lwc receipt brief --short` 生成接班摘要。`lwc ledger show` 分别展示投递、接手和验收事实，`lwc version-matrix` 核对目标分支、Host gitlink 与环境回执。参见[回执协议](docs/evidence-receipts.md)、[事项账本](docs/role-issue-ledger.md)和[版本矩阵清单](docs/version-matrix.md)。

用 `lwc doctor --verbose` 查看当前工作树的各个根与写入资格，用 `lwc cg status` 查看关系完整性。关系查询支持 `--require-complete`。`lwc storage` 提供只读存储分项体检。

日常循环只有四步：

1. 召回相关的已维护知识。
2. 在时效性重要时检查当前来源或代码。
3. 完成最小且经过验证的更新。
4. 验证检索、链接和适用的图投影。

大范围修订使用原子 changeset。完整的信任边界、前置条件、恢复方式和完成证据见
[Agent 工作流](docs/agent-workflow.md)。

## 时序记忆

时序记忆用紧凑事件记录发生了什么、为何作出决策、尝试过什么、结果如何，以及还有
哪些问题未解决。它与 Wiki 分工明确：时序召回解释历史，Wiki 表达当前稳定知识。

保留策略有明确上限，并保护置顶、未解决和仍然开放的矛盾事件。事件以结构化数据保存，
不会存成原始聊天记录，也不会静默合并相似事件。

[查看持久记忆指南 →](https://github.com/JanYork/llm-wiki-cli/wiki/Persistent-Memory-zh-CN)

## 多机器同步

Sync 通过 SSH 协调项目记忆、全局记忆或两者，同时把 Wiki 语义状态与 Git 发布分开。
Merge 会保留两边的唯一对象，冲突则以有界数据包交给 Agent 明确解决。

同步会话可持久恢复。LWC 不复制正在使用的 SQLite、WAL 或 SHM 文件，不重置工作树，
并把权威数据发布与可重建的搜索、图投影分成独立阶段。

[查看同步工作流与安全契约 →](docs/agent-workflow.md)

## 原子化多命令变更

Changeset 让多步骤知识更新在审核和校验完成前保持不可见。提交只在一个事务中发布
实际触及的权威实体，不影响无关的在线工作；同一实体发生版本冲突时会安全失败。

成功提交会为受支持的操作保存精确逆向补丁，从而在不替换整套 Wiki 的前提下执行
受保护的回滚。

草稿读取能看到同一批已暂存变更，而正式 SQLite 与 Markdown 保持不变。草稿使用轻量
稀疏覆盖层，不复制或 checkpoint 整个正式 Wiki。`changeset show` 只报告暂存操作、
版本号和可提交状态，不运行 lint。commit 只校验和应用本批涉及的实体，因此其他正式
写入会保留；同一实体发生版本冲突时提交失败，不覆盖任何一方。空草稿和阻塞级
lint error 会阻止提交；warning 和 info 只供审查，不阻塞发布。没有强制提交或自动
合并。只有经过
审计、且并非本批变更新增的既有债务，才能使用
`--allow-lint-issues --reason "reviewed pre-existing debt"`。提交后，还要用原先
固定的检索问题在正式状态复验。commit 会在发布前冻结已审查的草稿；此后的暂存
写入会返回 `changeset_frozen`。此时只能重试同一次 commit 完成恢复，或在明确冲突
后 discard，不能再向冻结草稿追加工作。

```bash
lwc --scope project changeset discard architecture-refresh
lwc --scope project changeset rollback <CHANGESET_ID>
```

discard 只删除未提交草稿。commit 会为触达实体写入带校验和的 inverse patch，并返回
精确的回滚 ID；rollback 只恢复这些实体，某个实体后来再次变化时会拒绝覆盖。
project 与 global changeset 相互独立；`--scope all` 无效；`init`、`maintenance`、
`checkpoint` 和嵌套 changeset 命令都会拒绝 `--changeset`。草稿不会生成第二套
Markdown 投影。如果结构化错误返回 `committed=true`，但仍有 cleanup 或
materialization 工作，不要重复执行知识变更；应执行响应中给出的恢复动作。

稀疏 commit 当前为 Source 新增/ingest、Page put/remove、schema、purpose 和记录型
search 提供精确 patch。检索权重与显式语义关系暂未提供稀疏 inverse patch，会在创建
checkpoint、获取正式库写锁或修改正式 Wiki 前返回 `changeset_sparse_unsupported`；
当前应将它们作为直接的单实体事务执行。

[查看 Changeset 指南 →](https://github.com/JanYork/llm-wiki-cli/wiki/Changesets-zh-CN)

## 作用域

| 作用域 | 用途 |
| --- | --- |
| project | 最近项目 Wiki 拥有的项目知识 |
| global | 可跨项目复用的知识 |
| all | 合并只读召回和协调式 Sync |

写入始终明确指向一个存储，LWC 不会隐式创建跨项目引用或链接。

[查看作用域与项目发现 →](https://github.com/JanYork/llm-wiki-cli/wiki/Scopes-and-Project-Discovery-zh-CN)

## 搜索与 CJK 文本

搜索是确定性的词法检索，并优先返回整理后的页面。标题、路径、摘要、正文、来源证明和
图证据分别计分；支持页面、来源、类型筛选，也能解释完整的评分过程。

CJK 文本使用相邻二元组并保留有用的一元词，拉丁文本使用小写字母数字词项。它不依赖
词典，因此对产品名、代码符号、中英混排和新兴词汇保持稳定。

### 显式检索权重与反馈

可审计的文档权重表达长期重要性；查询反馈只对同一词序指纹的候选项重排，并只保存
指纹而非原始查询。两者都不能让不相关内容进入结果。

[查看搜索与上下文指南 →](https://github.com/JanYork/llm-wiki-cli/wiki/Search-and-Context-zh-CN)

## 只读预览与 CodeGraph

`lwc view` 会以前台方式在本机回环地址启动项目预览并打开浏览器。Web
应用使用 TS + Lit 构建并嵌入二进制，运行时不依赖 CDN 或 Node；服务只
接受 GET/HEAD。页面、来源、Markdown、知识图以及可选代码图均从当前项目
只读加载，不会触发迁移、刷新或建图：

```bash
lwc view
lwc view --port 4173 --no-open
```

页面详情统一使用权威标题、摘要、类型、provenance、引用来源和时间戳。只有正文
开头 H1 与权威标题一致时，预览才会在展示层去重；正文含有至少三个 H2-H4 标题时，
预览会派生本地目录。这些展示规则不会改写权威正文或 Markdown 投影。

预览默认使用英文。通过页面内的 `中文` / `EN` 控件切换语言；浏览器会记住选择，
但不会自动翻译 Wiki 正文。知识图和代码图统一使用受 Obsidian 启发的 3D 关系视图，
采用小节点、常驻标签、细连线，并支持旋转与缩放。

<p align="center">
  <img src="https://raw.githubusercontent.com/JanYork/llm-wiki-cli/main/docs/images/lwc-codegraph-zh.png" alt="LWC 代码图" width="100%">
</p>

CodeGraph 仅用于项目，并且必须显式初始化。它可以回答符号、调用方、被调用方、依赖、
文件和影响范围，同时保持遥测关闭，并按所属文件原子更新图数据。

固定运行时识别 TypeScript、TSX、JavaScript、JSX、ArkTS、Python、Go、Rust、
Java、C、C++、C#、Razor、PHP、Ruby、Swift、Kotlin、Dart、Svelte、Vue、
Astro、Liquid、Pascal、Scala、Lua、Luau、Objective-C、R、Solidity、Nix、
YAML、Twig、XML、.properties、CFML、CFScript、CFQuery、COBOL、VB.NET、
Erlang 和 Terraform。

[查看 Viewer 指南 →](https://github.com/JanYork/llm-wiki-cli/wiki/Read-Only-Viewer-zh-CN) ·
[查看 CodeGraph 指南 →](https://github.com/JanYork/llm-wiki-cli/wiki/Code-Graph-zh-CN)

## 维护与投影

Lint、重建索引、Markdown 物化、压缩、checkpoint 和图投影都是显式操作。耗时工作
可持久追踪、观察、恢复，并按有界的单文档单元执行。

SQLite 始终保持权威；搜索索引、Markdown 和图存储都可以重建，不会改写来源历史或
当前 Wiki 知识。

`lwc lint` 保留 `total` 与 `counts` 作为统计全部问题的兼容字段，并增加只统计 error
的 `blocking_total`，以及统计 warning 和 info 的 `advisory_total`。当前确定性的
Markdown 建议包括正文 H1 冲突或重复、首次标题层级跳跃、以及过长的无分节正文；
只有完整性 error 会阻止 changeset commit。

说明：

- 维护命令会立即返回可持久追踪的 `work`。使用 `work status` 查看进度，或使用
  `work watch` 等待完成并读取 `work.result`。v10 到 v11 的 schema 迁移也会
  自动进入同一机制，普通命令不会再在前台执行迁移。
- `lint` 默认完全只读；只有这次检查确实需要进入持久操作历史时才加 `--record`。
- `maintenance reindex` 从 SQLite 重建派生搜索产物。
- `maintenance materialize` 从 SQLite 重建投影出来的 Markdown 树。
- `maintenance compact` 只尝试执行 WAL truncate checkpoint，不会顺带执行全量 FTS
  优化。应在 Wiki 空闲时运行，并检查返回的 `busy` 与 `after_bytes`；存在活动读取进程
  时会快速返回，不修改权威内容。
- 搜索查询默认是私有的；只有需要把查询文本写入持久化操作日志时，才加 `--record`。

`lwc checkpoint create <NAME>` 使用 SQLite 在线备份 API。执行
`lwc checkpoint restore <NAME>` 时，LWC 会先创建 `pre-restore-*` 安全
checkpoint，再恢复数据库并重建投影。受保护删除使用 `source remove <ID>` 和
`page remove <SLUG>`：仍被页面引用的来源、仍有入链的页面都会被拒绝删除。删除某
路径的当前来源时，该路径会明确停止跟踪，不会把旧版本悄悄恢复成“当前版本”。

多来源 ingest 或大范围页面替换应优先使用 changeset，而不是手动 checkpoint：
commit 使用稀疏 inverse patch，在短事务中只发布本批涉及的权威实体，并增量更新
正式 Markdown；不会自动复制整库。发布后会尝试 WAL truncate；
`wal_checkpointed=false` 表示活动读取进程阻止了立即截断，不表示权威数据提交
失败。

需要文件系统级外部备份时，应先停止正在运行的 `lwc` 命令并复制完整 `.lwc/`
目录；写入进程可能仍在使用 WAL 文件时，不要只复制 `wiki.db`。

[查看维护与诊断 →](https://github.com/JanYork/llm-wiki-cli/wiki/Maintenance-and-Diagnostics-zh-CN)

## 基准测试集

可选基准在调用者提供的脱敏语料上测量导入时间、搜索延迟、Recall@5/10、MRR 和
存储占用。公平比较需要固定机器、语料、查询集和运行条件，并比较多次运行的中位数。

[查看基准方法 →](benchmarks/README.md)


### LongMemEval-S 检索结果（v0.18.5）

**这是未调优的检索基线，而不是 LWC 在持续使用中的效果上限。** 实际使用时，模型可以主动评估证据，也可以响应用户纠正和相关性反馈，持续更新文档权重与查询反馈。因此，在反馈可靠、持续执行调优的情况下，实际检索效果有望优于这里的静态基线；本次未量化这部分增益。“被动调整”指响应反馈后由 Agent 执行更新，并非每次查询都会在后台自动学习。

2026 年 9 月 13 日，在 Apple M5 Pro Mac 上以 4 路并发完成两轮本地评测，
均处理 **500/500 题，其中 470 题计入检索指标**，使用固定版本 LongMemEval-S
数据集。第二轮复用第一轮保存的来源，500 题的检索排序全部一致。

| 指标 | 第一轮 | 第二轮 |
| --- | ---: | ---: |
| 处理题数 | 500 / 500 | 500 / 500 |
| 检索计分题数 | 470 | 470 |
| 排除的拒答题 | 30 | 30 |
| Recall@1 | 83.83% (394/470) | 83.83% (394/470) |
| Recall@3 | 91.49% (430/470) | 91.49% (430/470) |
| Recall@5 | 95.11% (447/470) | 95.11% (447/470) |
| Recall@10 | 97.66% (459/470) | 97.66% (459/470) |
| Recall@30 | 99.15% (466/470) | 99.15% (466/470) |
| Recall@50 | 99.15% (466/470) | 99.15% (466/470) |
| MRR | 0.883668 | 0.883668 |
| 平均延迟 | 509.883 ms | 679.759 ms |
| P50 | 507.697 ms | 665.454 ms |
| P90 | 663.061 ms | 931.238 ms |
| P95 | 731.766 ms | 990.375 ms |
| P99 | 888.555 ms | 1094.886 ms |

**以上结果没有进行主动调优。** 基准仅检索原始会话来源，不包含模型整理知识、
相关性反馈或权重更新。在实际 Agent 工作流中，模型可主动核对证据、整理知识，
并显式调整文档权重或针对具体查询提供反馈，以改善后续检索。这是由 Agent
依据证据执行的优化流程，并非每次搜索都会自动改变权重；收益取决于反馈质量，
本次基准尚未测量该收益。调优效果应使用未参与调优的题目验证，不能将测试答案
回填后再对同一批题自测。

这是本地检索成绩，不是官方榜单成绩或答案准确率。延迟反映 4 路并发负载，
不能作为受控的版本提速对比。[第一轮数据](benchmarks/results/2026-09-13-longmemeval-s-0185.json)
· [第二轮数据](benchmarks/results/2026-09-13-longmemeval-s-0185-second.json)
· [复现与评分口径](benchmarks/agent_memory/README.md#longmemeval-s)。

## 持久 Todo 与当前 Plan

Todo 保存延后处理的工作；Plan 保存当前执行目标、步骤、进度和 revision。两项能力
相互独立、按需启用，也不会自动互相转换。

有界生命周期上下文让 Agent 在新会话或上下文压缩后恢复当前计划与到期提醒，同时
避免暴露不必要的私密细节。

[查看 Todo 与 Plan 工作流 →](docs/agent-workflow.md#todo-and-plan)

## 限制与非目标

当前设计约束：

- 单机、单用户知识库；
- UTF-8 文本工作流；
- 每个 schema、purpose、source 或 page body 的输入上限为 64 MiB；
- 提供词法搜索，不提供语义向量检索。

这个 CLI 当前明确不做：

- 不内置 LLM 调用；
- 不接入向量数据库；
- 不提供守护进程或后台服务；
- 不提供 Web UI 或桌面 UI；
- 不提供直接编辑数据库的工作模式。

如果投影出来的 Markdown 发生漂移，就重建它；如果 SQLite 数据库结构有问题，就通过
CLI 和迁移修复，不要手工修改。

## 参与贡献

欢迎提交 issue 和 pull request，尤其是围绕以下方向：

- Agent 工作流的人机工程；
- 确定性的投影行为；
- 持久化引用与页面维护约定；
- 面向多语言技术语料的搜索质量。

提交 Pull Request 前请阅读 [CONTRIBUTING.md](CONTRIBUTING.md)。安全问题请按照 [SECURITY.md](SECURITY.md) 报告。

## 许可证

本项目使用 [Apache License 2.0](LICENSE)。

## 0.18.0 新增

Discussion 将可见澄清问答持久保存到 SQLite，支持最小粒度修订及带证据总结。CodeGraph 支持原生结果透传，Agent 契约发现与恢复输出得到改进。Codex 额外支持原生插件，其他宿主安装方式保持不变。参见 [Discussion](docs/discussion.md) 和 [Codex 插件](integrations/codex-lwc/README.md)。
