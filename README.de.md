# Soulsteads Model Router

🌐 [English](README.md) · [简体中文](README.zh-CN.md) · [Español](README.es.md) · [Português (Brasil)](README.pt-BR.md) · [日本語](README.ja.md) · [Deutsch](README.de.md) · [Bahasa Indonesia](README.id.md) · [Русский](README.ru.md) · [Français](README.fr.md)

Die englische README ist die maßgebliche Fassung. Bei Abweichungen gilt das Original. Diese Übersetzung bedeutet nicht, dass die Produktoberfläche lokalisiert ist.

<!-- English source: README.md at cacafd2832f7e3f8dcfc28d0d3183d1b639a7b41 (blob 293742802eb097ae91df6a2386b7aedc69194aa7). -->

![Model Router – Ein Endpunkt für Ihre Modelle.](assets/masthead.svg)

**[Einrichtung](docs/SETUP.md) · [Routing](docs/ROUTING.md) · [Alle Anleitungen](docs/README.md)**

<p>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache%202.0-blue" alt="License: Apache 2.0" /></a>
  <a href="https://github.com/soulsteads/soulsteads-model-router/actions/workflows/rust.yml"><img src="https://github.com/soulsteads/soulsteads-model-router/actions/workflows/rust.yml/badge.svg?branch=main" alt="GitHub Actions checks" /></a>
  <a href="https://github.com/soulsteads/soulsteads-model-router/releases/latest"><img src="https://img.shields.io/github/v/release/soulsteads/soulsteads-model-router" alt="Latest GitHub release" /></a>
  <img src="https://img.shields.io/badge/rust-2024-informational?logo=rust" alt="Rust 2024" />
  <img src="https://img.shields.io/badge/status-early%20release-yellow" alt="Status: early release" />
</p>

**Eine Adresse für alle Ihre kompatiblen Modelle.**

Model Router bietet OpenAI-kompatiblen Clients einen stabilen Endpunkt und Modellnamen, die Ihr Team gemeinsam nutzen kann. Verschieben Sie ein Modell auf einen neuen Server, ohne jede Anwendung neu zu konfigurieren; leiten Sie Anfragen anhand von Fähigkeiten und freier Kapazität an konfigurierte Backends weiter. Betreiber können Zugriffe verwalten und den Weg der Anfragen prüfen. Router leitet Anfragen weiter; es führt keine Modelle aus.

**[Model Router installieren](#install-model-router) · [Routingeditor ansehen](#see-your-routing-policy-before-applying-it)**

<a name="see-your-routing-policy-before-applying-it"></a>

## Routingrichtlinie vor der Anwendung ansehen

Im visuellen Editor aus aktuellem Quellcode (nicht im veröffentlichten Paket v0.4.0 enthalten) sehen Sie, welche Anfragen an welche Modelle gehen, können Regeln umsortieren, Ziele ändern und die Auswahlreihenfolge vorab prüfen. Validieren Sie einen Entwurf vor dem Export; die Validierung ändert den laufenden Router nicht.

![Visueller Routingeditor mit sortierten Regeln, Zielmodellen und lokalem Entscheidungsmodell](docs/images/routing-editor.png)

*Tatsächliches Router-Dashboard aus aktuellem Quellcode (`3924f68`), mit verwerfbaren Beispielaliasen. Der visuelle Editor ist nicht im veröffentlichten Paket v0.4.0 enthalten.* [Vorschau des Routingablaufs ansehen](docs/images/routing-flow.png) · [Routing-Anleitung](docs/ROUTING.md)

<a name="what-you-can-do"></a>

## Was Sie tun können

- **Client-Konfiguration vereinfachen.** Geben Sie OpenAI-kompatiblen Anwendungen einen Endpunkt und beschränken Sie jeden Client-Schlüssel auf die benötigten Modellnamen.
- **Server besser auslasten.** Im verwalteten Modus (managed mode) leiten Sie Anfragen anhand deklarierter Fähigkeiten und freier Kapazität an geeignete Backends weiter.
- **Sehen, wohin Anfragen gehen.** Überprüfen Sie Backend-Zustand, Kapazität und Anfragezeiten in der Betreiberkonsole.

<a name="model-router-and-gateway-have-different-jobs"></a>

Router leitet Anfragen an Modellserver weiter, die Sie bereits betreiben. Es lädt keine Modelle herunter und führt sie nicht aus; die Kompatibilität hängt von Backend und Anfrage ab. [Agent Gateway](https://github.com/soulsteads/soulsteads-agent-gateway) hat eine andere Aufgabe: den Zugriff auf Aktionen externer Dienste zu kontrollieren.

<a name="where-it-helps"></a>

## Wo es hilft

- **Ein Modell verschieben, ohne jede Anwendung ausfindig zu machen.** Ihre Chat-Anwendung und Ihr Programmierassistent nutzen beide `team-chat`. Wenn Sie dieses Modell auf einen leistungsfähigeren Rechner verschieben, aktualisieren Sie die Route, statt jede Anwendung neu zu konfigurieren.
- **Zwei Rechner gemeinsam nutzen, ohne sie als identisch zu behandeln.** Angenommen, ein Server verarbeitet Text und der andere kann auch Bilder lesen. Bei konfigurierten kompatiblen Backends kann eine Anfrage mit Screenshot an einen Server gehen, der Bilder akzeptiert, statt auf dem reinen Textserver zu scheitern. Wenn mehrere Server geeignet sind, kann Router die freie Kapazität berücksichtigen.
- **Herausfinden, warum der Teamchat langsam wirkt.** Öffnen Sie die Betreiberkonsole und prüfen Sie, ob ein Backend gestört ist oder alle seine Anfrageplätze belegt sind. So haben Sie einen Ansatzpunkt, bevor Sie Clients ändern oder über Modelleinstellungen spekulieren.

<a name="one-address-doesnt-mean-one-policy"></a>

## Eine Adresse bedeutet nicht nur eine Richtlinie

Ein gemeinsamer Endpunkt kann verschiedenen Anwendungen weiterhin unterschiedliche Zugriffsrechte geben. Erlauben Sie beispielsweise einem allgemeinen Chat-Client nur den Zugriff auf Ihr Alltagsmodell, einem Programmier-Client dagegen ein separates Programmiermodell. Wenn Sie eine Routingregel vor ihrem Einsatz testen möchten, zeichnet der [Schattenmodus (shadow mode)](docs/ROUTING.md#shadow-mode) auf, was die Regel ausgewählt hätte, ohne die Anfrage an dieses alternative Ziel zu senden.

<a name="supported-routes"></a>

## Unterstützte Routen

- **Multimodale LLMs:** Text- und Bildeingaben über Chat Completions (`/v1/chat/completions`) an kompatible Vision-Modelle weiterleiten.
- **Embeddings:** Embedding-Anfragen über `/v1/embeddings` an dafür vorgesehene Modellaliase weiterleiten.
- **Sprache zu Text (STT):** Audio über `/v1/audio/transcriptions` transkribieren.
- **Text zu Sprache (TTS):** Gesprochenes Audio über `/v1/audio/speech` erzeugen.
- **Entscheidungsmodelle:** Ein konfiguriertes Modell zur Auswahl unter autorisierten Routingzielen einsetzen, wenn keine Regel passt.

Einrichtung und Einschränkungen finden Sie in der [Kompatibilitätsanleitung](docs/COMPATIBILITY.md), der [Audio-API-Anleitung](docs/AUDIO-API.md) und der [Routing-Anleitung](docs/ROUTING.md).

*Teil der [Soulsteads-Infrastruktur für Agententeams](https://github.com/soulsteads/soulsteads). Nutzen Sie Router eigenständig mit kompatiblen Anwendungen.*

<a name="before-you-start"></a>

## Vor dem Start

Das veröffentlichte Paket benötigt einen vorhandenen Modellserver, um eine Route einzurichten. Builds aus aktuellem Quellcode können einen leeren Router starten und später einen Modellserver verbinden. Nutzen Sie ein vertrauenswürdiges Netzwerk oder Loopback; setzen Sie Router nicht direkt dem Internet aus.

<a name="try-it"></a>

<a name="install-model-router"></a>

## Model Router installieren

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-model-router/main/install.sh | bash
```

Dies installiert die **neueste stabile veröffentlichte CLI** (derzeit v0.4.0), ohne Checkout oder Rust; es startet keinen Dienst. Wenn Sie bereits einen Modellserver haben, folgen Sie dem [Schnellstart der veröffentlichten Version](docs/SETUP.md#quickstart-with-a-release-binary), um Ihre erste tatsächliche Route einzurichten. [Homebrew und weitere Pakete](https://github.com/soulsteads/soulsteads/blob/main/docs/HOMEBREW.md) sind ebenfalls verfügbar.

[Version wählen oder aus dem Quellcode bauen](docs/SETUP.md#choose-an-installation-version).

<a name="ask-your-agent"></a><a name="set-it-up-yourself"></a>

**Noch keinen Modellserver?** Die Ersteinrichtung mit einem leeren Router ist in einem Build aus aktuellem Quellcode verfügbar, nicht in v0.4.0. Folgen Sie [Ersten Modellserver verbinden](docs/FIRST-RUN.md), um Router zu bauen, `soulsteads-router setup init DIR` auszuführen und die lokale Konsole ohne konfigurierten Endpunkt zu öffnen. Sie können einen Modellserver registrieren, sobald er bereit ist; bis dahin kann Router keine Inferenzanfragen bedienen.

<a name="guides"></a>

## Anleitungen

- [Architektur](docs/ARCHITECTURE.md): Grenzen öffentlicher Komponenten und Anfragepfade.
- [Einrichtung](docs/SETUP.md): Build, Konfiguration, erste Anfrage und Dienstinstallationsprogramm.
- [Kompatibilität](docs/COMPATIBILITY.md): Endpunkte, unterstützte Anfrageformen und Grenzen.
- [Betrieb](docs/OPERATIONS.md): Status, Zustand, Zeitlimits, Neuladen und sichere Aktualisierungen.
- [Schlüssel](docs/KEYS.md): Verifier-Speicher, Lebenszyklus der Zugangsdaten, Backup und Wiederherstellung.
- [Entwicklung](docs/DEVELOPMENT.md): Tests, bekannte Einschränkungen der Test-Fixtures und Release-Prüfungen.
- [Migration](docs/MIGRATION.md): bestehenden Client sicher umziehen, mit Rückrollmöglichkeit.
- [Debian-Paket](docs/DEBIAN.md): `.deb` erstellen und installieren.
- [Gesamte Dokumentation](docs/README.md): Beobachtbarkeit, erweiterte Modi und Integrationen.

<a name="license-and-release-status"></a>

## Lizenz und Veröffentlichungsstatus

Lizenziert unter der [Apache License 2.0](LICENSE).

Dies ist eine frühe Veröffentlichung. Prüfen Sie die [Kompatibilitätsgrenzen](docs/COMPATIBILITY.md) und verifizieren Sie Client, Modell und Route, bevor Sie bestehende Workloads migrieren.

<!-- Soulsteads project concept and direction: Scott Glover (scottgl@gmail.com). -->
