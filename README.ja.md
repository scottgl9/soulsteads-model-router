# Soulsteads Model Router

🌐 [English](README.md) · [简体中文](README.zh-CN.md) · [Español](README.es.md) · [Português (Brasil)](README.pt-BR.md) · [日本語](README.ja.md) · [Deutsch](README.de.md) · [Bahasa Indonesia](README.id.md) · [Русский](README.ru.md) · [Français](README.fr.md)

英語版 README が正本です。相違がある場合は英語版を確認してください。この翻訳は製品 UI の多言語対応を意味するものではありません。

<!-- English source: README.md at cacafd2832f7e3f8dcfc28d0d3183d1b639a7b41 (blob 293742802eb097ae91df6a2386b7aedc69194aa7). -->

![Model Router — 複数のモデルに一つのエンドポイント。](assets/masthead.svg)

**[セットアップ](docs/SETUP.md) · [ルーティング](docs/ROUTING.md) · [すべてのガイド](docs/README.md)**

<p>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache%202.0-blue" alt="License: Apache 2.0" /></a>
  <a href="https://github.com/soulsteads/soulsteads-model-router/actions/workflows/rust.yml"><img src="https://github.com/soulsteads/soulsteads-model-router/actions/workflows/rust.yml/badge.svg?branch=main" alt="GitHub Actions checks" /></a>
  <a href="https://github.com/soulsteads/soulsteads-model-router/releases/latest"><img src="https://img.shields.io/github/v/release/soulsteads/soulsteads-model-router" alt="Latest GitHub release" /></a>
  <img src="https://img.shields.io/badge/rust-2024-informational?logo=rust" alt="Rust 2024" />
  <img src="https://img.shields.io/badge/status-early%20release-yellow" alt="Status: early release" />
</p>

**対応するすべてのモデルに一つのアドレス。**

Model Router は、OpenAI 互換クライアントに安定したエンドポイントとチームで共有できるモデル名を提供します。各アプリの設定をやり直さずにモデルを新しいサーバーへ移動し、設定済みのバックエンドに機能と空き容量に基づいてリクエストをルーティングできます。運用者はアクセスを管理し、リクエストの行き先を確認できます。Router はリクエストを転送するもので、モデルを実行しません。

**[Model Router をインストール](#install-model-router) · [ルーティングエディターを見る](#see-your-routing-policy-before-applying-it)**

<a name="see-your-routing-policy-before-applying-it"></a>

## 適用前にルーティングポリシーを確認

現在のソースに含まれるビジュアルエディター（公開済み v0.4.0 パッケージには含まれません）では、どのリクエストがどのモデルに送られるかの確認、ルールの並べ替え、対象の変更、選択順序のプレビューができます。ドラフトをエクスポートする前に検証します。検証は稼働中の Router を変更しません。

![順序付けられたルール、対象モデル、ローカル判断モデルが表示されたビジュアルルーティングエディター](docs/images/routing-editor.png)

*現在のソース（`3924f68`）から起動した実際の Router ダッシュボード。使い捨ての例示用エイリアスを使用しています。公開済みの v0.4.0 パッケージにはビジュアルエディターが含まれていません。* [ルーティングフローのプレビューを見る](docs/images/routing-flow.png) · [ルーティングガイド](docs/ROUTING.md)

<a name="what-you-can-do"></a>

## できること

- **クライアント設定を簡単にする。** OpenAI 互換アプリに一つのエンドポイントを提供し、各クライアントキーを必要なモデル名に制限します。
- **サーバーをより効率的に活用する。** 管理モード（managed mode）では、宣言された機能と空き容量に基づき、条件を満たすバックエンドにリクエストをルーティングします。
- **リクエストの行き先を確認する。** オペレーターコンソールでバックエンドの健全性、容量、リクエストの所要時間を確認できます。

<a name="model-router-and-gateway-have-different-jobs"></a>

Router は既に稼働しているモデルサーバーにリクエストを転送します。モデルのダウンロードや実行は行いません。互換性はバックエンドとリクエストに依存します。[Agent Gateway](https://github.com/soulsteads/soulsteads-agent-gateway) の役割は異なり、外部サービスの操作へのアクセスを制御します。

<a name="where-it-helps"></a>

## どのような場面で役立つか

- **アプリを一つずつ確認せずにモデルを移動する。** チャットアプリとコーディングアシスタントがどちらも `team-chat` を使用しているとします。そのモデルをより大きなマシンに移す場合、各アプリの設定ではなくルートを更新します。
- **二台のマシンを同一視せずに共有する。** 一つのサーバーはテキストを処理し、もう一つは画像も読み取れるとします。対応するバックエンドが設定されていれば、スクリーンショットを含むリクエストを画像対応サーバーに送れます。テキスト専用サーバーで失敗させる必要はありません。複数のサーバーが条件を満たす場合、Router は空き容量を考慮できます。
- **チームのチャットが遅い理由を調べる。** オペレーターコンソールでバックエンドが不健全な状態か、リクエスト処理枠が満杯かを確認できます。クライアントの設定を変えたり、モデル設定を推測したりする前の調査の起点になります。

<a name="one-address-doesnt-mean-one-policy"></a>

## 一つのアドレスでもポリシーは分けられる

共有エンドポイントでも、アプリごとに異なるアクセス権を付与できます。例えば、一般的なチャットクライアントには日常用モデルのみを、コーディングクライアントには別のコーディング用モデルへのアクセスを与えます。ルーティングルールを使用前に試したい場合、[シャドーモード（shadow mode）](docs/ROUTING.md#shadow-mode) は代替先にリクエストを送らずに、ルールが何を選んだかを記録します。

<a name="supported-routes"></a>

## 対応するルート

- **マルチモーダル LLM：** Chat Completions（`/v1/chat/completions`）を介してテキストと画像の入力を対応する画像認識モデルにルーティングします。
- **埋め込み（Embeddings）：** `/v1/embeddings` を介して埋め込みリクエストを専用モデルエイリアスにルーティングします。
- **音声認識（STT）：** `/v1/audio/transcriptions` を介して音声を書き起こします。
- **音声合成（TTS）：** `/v1/audio/speech` を介して音声を生成します。
- **判断モデル：** 一致するルールがない場合、設定済みのモデルを使用して許可されたルーティング先から選択します。

セットアップと制限については、[互換性ガイド](docs/COMPATIBILITY.md)、[音声 API ガイド](docs/AUDIO-API.md)、[ルーティングガイド](docs/ROUTING.md)を参照してください。

*[Soulsteads のチーム向けエージェント基盤](https://github.com/soulsteads/soulsteads) の一部です。対応するアプリケーションと単独で利用できます。*

<a name="before-you-start"></a>

## 始める前に

公開済みパッケージでルートを設定するには既存のモデルサーバーが必要です。現在のソースビルドでは空の Router を起動し、後からモデルサーバーを接続できます。信頼できるネットワークかループバックを使用し、Router をインターネットに直接公開しないでください。

<a name="try-it"></a>

<a name="install-model-router"></a>

## Model Router をインストール

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-model-router/main/install.sh | bash
```

公開済みの **最新安定版 CLI**（現在は v0.4.0） をインストールします。チェックアウトや Rust は不要で、サービスは起動しません。既にモデルサーバーがある場合は、[リリース版クイックスタート](docs/SETUP.md#quickstart-with-a-release-binary)に従って最初の実際のルートを設定してください。[Homebrew とその他のパッケージ](https://github.com/soulsteads/soulsteads/blob/main/docs/HOMEBREW.md)も利用できます。

[バージョンを指定する、またはソースからビルドする](docs/SETUP.md#choose-an-installation-version).

<a name="ask-your-agent"></a><a name="set-it-up-yourself"></a>

**まだモデルサーバーがない場合は？** 空の構成からの初期設定は現在のソースビルドで利用できますが、v0.4.0 には含まれません。[最初のモデルサーバーを接続する](docs/FIRST-RUN.md) に従って Router をビルドし、`soulsteads-router setup init DIR` を実行して、エンドポイント未設定のローカルコンソールを開きます。モデルサーバーが準備できたら登録できます。それまでは Router は推論を提供できません。

<a name="guides"></a>

## ガイド

- [アーキテクチャ](docs/ARCHITECTURE.md)：公開コンポーネントの境界とリクエスト経路。
- [セットアップ](docs/SETUP.md)：ビルド、設定、最初のリクエスト、サービスインストーラー。
- [互換性](docs/COMPATIBILITY.md)：エンドポイント、対応リクエスト形式、制限。
- [運用](docs/OPERATIONS.md)：状態、健全性、期限、再読み込み、安全な更新。
- [キー](docs/KEYS.md)：検証子ストア、資格情報のライフサイクル、バックアップ、復元。
- [開発](docs/DEVELOPMENT.md)：テスト、既知のテストフィクスチャ制限、リリースチェック。
- [移行](docs/MIGRATION.md)：既存クライアントを安全に移行し、ロールバックできるようにする。
- [Debian パッケージ](docs/DEBIAN.md)：`.deb` のビルドとインストール。
- [すべてのドキュメント](docs/README.md)：可観測性、高度なモード、統合。

<a name="license-and-release-status"></a>

## ライセンスとリリース状況

[Apache License 2.0](LICENSE) に基づいてライセンスされています。

これは初期リリースです。既存のワークロードを移行する前に [互換性の制限](docs/COMPATIBILITY.md) を確認し、クライアント、モデル、ルートを検証してください。

<!-- Soulsteads project concept and direction: Scott Glover (scottgl@gmail.com). -->
