# Soulsteads Model Router

🌐 [English](README.md) · [简体中文](README.zh-CN.md) · [Español](README.es.md) · [Português (Brasil)](README.pt-BR.md) · [日本語](README.ja.md) · [Deutsch](README.de.md) · [Bahasa Indonesia](README.id.md) · [Русский](README.ru.md) · [Français](README.fr.md)

本译文以英文 README 为准；如有差异，请参阅英文原文。产品界面语言支持情况不因本译文而改变。

<!-- English source: README.md at cacafd2832f7e3f8dcfc28d0d3183d1b639a7b41 (blob 293742802eb097ae91df6a2386b7aedc69194aa7). -->

![Model Router — 为你的模型提供统一端点。](assets/masthead.svg)

**[配置](docs/SETUP.md) · [路由](docs/ROUTING.md) · [全部指南](docs/README.md)**

<p>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache%202.0-blue" alt="License: Apache 2.0" /></a>
  <a href="https://github.com/soulsteads/soulsteads-model-router/actions/workflows/rust.yml"><img src="https://github.com/soulsteads/soulsteads-model-router/actions/workflows/rust.yml/badge.svg?branch=main" alt="GitHub Actions checks" /></a>
  <a href="https://github.com/soulsteads/soulsteads-model-router/releases/latest"><img src="https://img.shields.io/github/v/release/soulsteads/soulsteads-model-router" alt="Latest GitHub release" /></a>
  <img src="https://img.shields.io/badge/rust-2024-informational?logo=rust" alt="Rust 2024" />
  <img src="https://img.shields.io/badge/status-early%20release-yellow" alt="Status: early release" />
</p>

**为所有兼容的模型提供一个地址。**

Model Router 为兼容 OpenAI 的客户端提供稳定的端点和团队可共享的模型名称。将模型迁移到新服务器，无需重新配置每个应用；根据已配置后端的能力和可用容量路由请求。操作员可以管理访问权限并检查请求流向。Router 转发请求，但不会运行模型。

**[安装 Model Router](#install-model-router) · [查看路由编辑器](#see-your-routing-policy-before-applying-it)**

<a name="see-your-routing-policy-before-applying-it"></a>

## 在应用之前查看路由策略

当前源码中的可视化编辑器（已发布的 v0.4.0 软件包不包含）可用于查看哪些请求流向哪些模型、重新排序规则、修改目标并预览选择顺序。导出草稿前先验证；验证不会改变正在运行的 Router。

![可视化路由编辑器显示有序规则、对应的目标模型和本地决策模型](docs/images/routing-editor.png)

*基于当前源码（`3924f68`）运行的真实 Router 控制台，使用可丢弃的示例别名。已发布的 v0.4.0 软件包不包含可视化编辑器。* [查看路由流程预览](docs/images/routing-flow.png) · [路由指南](docs/ROUTING.md)

<a name="what-you-can-do"></a>

## 可以用它做什么

- **简化客户端配置。** 为兼容 OpenAI 的应用提供一个端点，并把每个客户端密钥限制为其所需的模型名称。
- **更充分地利用服务器。** 在托管模式（managed mode）下，根据声明的能力和可用容量，将请求路由至符合条件的后端。
- **查看请求流向。** 在操作员控制台中检查后端的健康状态、容量和请求耗时。

<a name="model-router-and-gateway-have-different-jobs"></a>

Router 将请求转发给你已运行的模型服务器。它不会下载或运行模型，兼容性取决于后端和请求。[Agent Gateway](https://github.com/soulsteads/soulsteads-agent-gateway) 的职责不同：控制对外部服务操作的访问。

<a name="where-it-helps"></a>

## 能解决哪些问题

- **迁移模型时无需逐个查找应用。** 你的聊天应用与编程助手都使用 `team-chat`。当你将模型移到更大的机器时，只需更新路由，无需更改每个应用的设置。
- **共享两台机器，不必把它们当作完全相同的服务器。** 假设一台处理文本，另一台还可以识别图像。配置兼容后端后，含截图的请求可以发往接受图像的服务器，而不是在纯文本服务器上失败。如果多个服务器符合条件，Router 可以考虑可用容量。
- **了解团队聊天为何变慢。** 打开操作员控制台，检查后端是否处于异常状态，或其请求处理槽位是否已满。这样在修改客户端或猜测模型设置之前，就有了排查起点。

<a name="one-address-doesnt-mean-one-policy"></a>

## 一个地址不意味着一套策略

共享端点仍然可以为不同应用赋予不同的访问权限。例如，普通聊天客户端仅能使用日常模型，而编程客户端可访问独立的编程模型。如果想在使用前测试路由规则，[影子模式（shadow mode）](docs/ROUTING.md#shadow-mode) 会记录规则原本会选择的目标，而不会向该备选目标发送请求。

<a name="supported-routes"></a>

## 支持的路由

- **多模态 LLM：** 通过 Chat Completions（`/v1/chat/completions`）将文本和图像输入路由至兼容的视觉模型。
- **嵌入向量（Embeddings）：** 通过 `/v1/embeddings` 将嵌入请求路由至专用模型别名。
- **语音转文本（STT）：** 通过 `/v1/audio/transcriptions` 转录音频。
- **文本转语音（TTS）：** 通过 `/v1/audio/speech` 生成语音。
- **决策模型：** 当没有规则匹配时，使用已配置的模型从获授权的路由目标中进行选择。

有关配置与限制，请参阅[兼容性指南](docs/COMPATIBILITY.md)、[音频 API 指南](docs/AUDIO-API.md)和[路由指南](docs/ROUTING.md)。

*属于 [Soulsteads 团队智能体基础设施](https://github.com/soulsteads/soulsteads) 的一部分。可独立搭配兼容的应用使用。*

<a name="before-you-start"></a>

## 开始之前

已发布的软件包需要现有模型服务器才能配置路由。当前源码构建可以从空 Router 启动，之后再连接模型服务器。请使用受信任的网络或 loopback（环回地址）；不要将 Router 直接暴露在互联网上。

<a name="try-it"></a>

<a name="install-model-router"></a>

## 安装 Model Router

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-model-router/main/install.sh | bash
```

此命令安装已发布的 **最新稳定版 CLI**（目前为 v0.4.0），无需检出代码或安装 Rust；不会启动服务。如果已有模型服务器，请按照[发布版本快速入门](docs/SETUP.md#quickstart-with-a-release-binary)配置第一条实际路由。也提供 [Homebrew 和其他软件包](https://github.com/soulsteads/soulsteads/blob/main/docs/HOMEBREW.md)。

[选择版本或从源码构建](docs/SETUP.md#choose-an-installation-version).

<a name="ask-your-agent"></a><a name="set-it-up-yourself"></a>

**还没有模型服务器？** 空配置启动的引导流程在当前源码构建中可用，不在 v0.4.0 中。按照[连接第一个模型服务器](docs/FIRST-RUN.md)构建 Router，运行 `soulsteads-router setup init DIR` 并在未配置端点的情况下打开本地控制台。模型服务器就绪后可以注册；在此之前 Router 无法提供推理服务。

<a name="guides"></a>

## 指南

- [架构](docs/ARCHITECTURE.md)：公共组件边界及请求路径。
- [配置](docs/SETUP.md)：构建、配置、首次请求和服务安装器。
- [兼容性](docs/COMPATIBILITY.md)：端点、支持的请求格式及限制。
- [运维](docs/OPERATIONS.md)：状态、健康状况、截止时间、重载和安全更新。
- [密钥](docs/KEYS.md)：验证器存储、凭据生命周期、备份与恢复。
- [开发](docs/DEVELOPMENT.md)：测试、已知测试夹具限制、发布检查。
- [迁移](docs/MIGRATION.md)：安全迁移现有客户端，并可回滚。
- [Debian 软件包](docs/DEBIAN.md)：构建并安装 `.deb`。
- [全部文档](docs/README.md)：可观测性、高级模式和集成。

<a name="license-and-release-status"></a>

## 许可证与发布状态

采用 [Apache License 2.0](LICENSE) 许可证。

这是早期发布版本。迁移现有工作负载之前，请查看[兼容性限制](docs/COMPATIBILITY.md)，并验证客户端、模型和路由。

<!-- Soulsteads project concept and direction: Scott Glover (scottgl@gmail.com). -->
