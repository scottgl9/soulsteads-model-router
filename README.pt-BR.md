# Soulsteads Model Router

🌐 [English](README.md) · [简体中文](README.zh-CN.md) · [Español](README.es.md) · [Português (Brasil)](README.pt-BR.md) · [日本語](README.ja.md) · [Deutsch](README.de.md) · [Bahasa Indonesia](README.id.md) · [Русский](README.ru.md) · [Français](README.fr.md)

O README em inglês é a referência canônica; em caso de divergência, consulte o original. Esta tradução não implica que a interface do produto esteja localizada.

<!-- English source: README.md at cacafd2832f7e3f8dcfc28d0d3183d1b639a7b41 (blob 293742802eb097ae91df6a2386b7aedc69194aa7). -->

![Model Router: um endpoint para seus modelos.](assets/masthead.svg)

**[Configuração](docs/SETUP.md) · [Roteamento](docs/ROUTING.md) · [Todos os guias](docs/README.md)**

<p>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache%202.0-blue" alt="License: Apache 2.0" /></a>
  <a href="https://github.com/soulsteads/soulsteads-model-router/actions/workflows/rust.yml"><img src="https://github.com/soulsteads/soulsteads-model-router/actions/workflows/rust.yml/badge.svg?branch=main" alt="GitHub Actions checks" /></a>
  <a href="https://github.com/soulsteads/soulsteads-model-router/releases/latest"><img src="https://img.shields.io/github/v/release/soulsteads/soulsteads-model-router" alt="Latest GitHub release" /></a>
  <img src="https://img.shields.io/badge/rust-2024-informational?logo=rust" alt="Rust 2024" />
  <img src="https://img.shields.io/badge/status-early%20release-yellow" alt="Status: early release" />
</p>

**Um endereço para todos os seus modelos compatíveis.**

O Model Router oferece aos clientes compatíveis com OpenAI um endpoint estável e nomes de modelos que sua equipe pode compartilhar. Mova um modelo para um novo servidor sem reconfigurar cada aplicativo; encaminhe solicitações para backends configurados com base em suas capacidades e capacidade disponível. Os operadores podem gerenciar o acesso e verificar para onde vão as solicitações. O Router encaminha solicitações; não executa modelos.

**[Instale o Model Router](#install-model-router) · [Veja o editor de roteamento](#see-your-routing-policy-before-applying-it)**

<a name="see-your-routing-policy-before-applying-it"></a>

## Veja sua política de roteamento antes de aplicá-la

O editor visual do código-fonte atual (não incluído no pacote publicado v0.4.0) permite ver quais solicitações vão para quais modelos, reordenar regras, alterar destinos e visualizar a ordem de seleção. Valide um rascunho antes de exportá-lo; a validação não altera o Router em execução.

![Editor visual de roteamento mostrando regras ordenadas, seus modelos de destino e um modelo de decisão local](docs/images/routing-editor.png)

*Painel real do Router a partir do código-fonte atual (`3924f68`), com aliases de exemplo descartáveis. O editor visual não está incluído no pacote publicado v0.4.0.* [Veja a prévia do fluxo de roteamento](docs/images/routing-flow.png) · [Guia de roteamento](docs/ROUTING.md)

<a name="what-you-can-do"></a>

## O que você pode fazer

- **Simplifique a configuração do cliente.** Forneça um único endpoint aos aplicativos compatíveis com OpenAI e limite cada chave de cliente aos nomes de modelo necessários.
- **Aproveite melhor seus servidores.** No modo gerenciado, encaminhe solicitações para backends elegíveis usando capacidades declaradas e capacidade disponível.
- **Veja para onde vão as solicitações.** Verifique a saúde, a capacidade e os tempos das solicitações no console do operador.

<a name="model-router-and-gateway-have-different-jobs"></a>

Router encaminha solicitações para servidores de modelos que você já executa. Ele não baixa nem executa modelos, e a compatibilidade depende do backend e da solicitação. [Agent Gateway](https://github.com/soulsteads/soulsteads-agent-gateway) tem outra função: controlar o acesso a ações de serviços externos.

<a name="where-it-helps"></a>

## Onde ajuda

- **Mova um modelo sem ter que procurar cada aplicativo.** Seu aplicativo de chat e seu assistente de programação usam `team-chat`. Ao mover esse modelo para uma máquina maior, atualize a rota em vez de mudar as configurações de cada aplicativo.
- **Compartilhe duas máquinas sem tratá-las como idênticas.** Imagine que um servidor processa texto e o outro também consegue ler imagens. Com backends compatíveis configurados, uma solicitação com captura de tela pode ir para o servidor que aceita imagens em vez de falhar no servidor somente de texto. Se mais de um servidor for elegível, o Router pode considerar a capacidade disponível.
- **Descubra por que o chat da equipe parece lento.** Abra o console do operador para verificar se um backend está com problemas de saúde ou se suas vagas para solicitações estão preenchidas. Assim, você tem um ponto de partida antes de alterar clientes ou tentar adivinhar configurações de modelo.

<a name="one-address-doesnt-mean-one-policy"></a>

## Um endereço não significa uma única política

Um endpoint compartilhado ainda pode oferecer acessos diferentes a aplicativos diferentes. Por exemplo, forneça a um cliente de chat geral apenas seu modelo cotidiano e a um cliente de programação acesso a um modelo separado de programação. Se quiser testar uma regra de roteamento antes de usá-la, o [modo sombra (shadow mode)](docs/ROUTING.md#shadow-mode) registra o que a regra teria escolhido sem enviar a solicitação à alternativa.

<a name="supported-routes"></a>

## Rotas compatíveis

- **LLMs multimodais:** encaminhe entradas de texto e imagem para modelos de visão compatíveis via Chat Completions (`/v1/chat/completions`).
- **Embeddings:** encaminhe solicitações de embeddings para aliases de modelos dedicados via `/v1/embeddings`.
- **Fala em texto (STT):** transcreva áudio via `/v1/audio/transcriptions`.
- **Texto em fala (TTS):** gere áudio falado via `/v1/audio/speech`.
- **Modelos de decisão:** use um modelo configurado para escolher entre destinos de roteamento autorizados quando nenhuma regra corresponder.

Veja o [guia de compatibilidade](docs/COMPATIBILITY.md), o [guia da API de áudio](docs/AUDIO-API.md) e o [guia de roteamento](docs/ROUTING.md) para configuração e limites.

*Parte da [infraestrutura de equipes de agentes Soulsteads](https://github.com/soulsteads/soulsteads). Use-o de forma independente com aplicativos compatíveis.*

<a name="before-you-start"></a>

## Antes de começar

O pacote publicado exige um servidor de modelos existente para configurar uma rota. Builds do código-fonte atual podem iniciar o Router vazio e conectar um servidor de modelos depois. Use uma rede confiável ou loopback; não exponha o Router diretamente à internet.

<a name="try-it"></a>

<a name="install-model-router"></a>

## Instale o Model Router

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-model-router/main/install.sh | bash
```

Isso instala a **versão estável mais recente da CLI** publicada (atualmente v0.4.0), sem checkout do repositório nem Rust; não inicia um serviço. Se você já tiver um servidor de modelos, siga o [guia rápido da versão publicada](docs/SETUP.md#quickstart-with-a-release-binary) para configurar sua primeira rota real. [Homebrew e outros pacotes](https://github.com/soulsteads/soulsteads/blob/main/docs/HOMEBREW.md) também estão disponíveis.

[Escolher uma versão ou compilar a partir do código-fonte](docs/SETUP.md#choose-an-installation-version).

<a name="ask-your-agent"></a><a name="set-it-up-yourself"></a>

**Ainda não tem servidor de modelos?** A configuração inicial do Router vazio está disponível em uma build do código-fonte atual, não na v0.4.0. Siga [Conecte seu primeiro servidor de modelos](docs/FIRST-RUN.md) para compilar o Router, executar `soulsteads-router setup init DIR` e abrir o console local sem um endpoint configurado. Você poderá registrar um servidor de modelos quando estiver pronto; até lá, o Router não poderá servir inferência.

<a name="guides"></a>

## Guias

- [Arquitetura](docs/ARCHITECTURE.md): limites dos componentes públicos e caminhos das solicitações.
- [Configuração](docs/SETUP.md): compilação, configuração, primeira solicitação e instalador de serviço.
- [Compatibilidade](docs/COMPATIBILITY.md): endpoints, formatos de solicitação compatíveis, limites.
- [Operações](docs/OPERATIONS.md): estado, saúde, prazos, recarga e atualizações seguras.
- [Chaves](docs/KEYS.md): armazenamento de verificadores, ciclo de vida de credenciais, backup e restauração.
- [Desenvolvimento](docs/DEVELOPMENT.md): testes, limitações conhecidas dos ambientes de teste e verificações de lançamento.
- [Migração](docs/MIGRATION.md): mova um cliente existente com segurança, com reversão.
- [Pacote Debian](docs/DEBIAN.md): compile e instale o `.deb`.
- [Toda a documentação](docs/README.md): observabilidade, modos avançados e integrações.

<a name="license-and-release-status"></a>

## Licença e estado da versão

Licenciado sob a [Licença Apache 2.0](LICENSE).

Esta é uma versão inicial. Revise os [limites de compatibilidade](docs/COMPATIBILITY.md) e verifique seu cliente, modelo e rota antes de migrar cargas de trabalho existentes.

<!-- Soulsteads project concept and direction: Scott Glover (scottgl@gmail.com). -->
