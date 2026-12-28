# Soulsteads Model Router

🌐 [English](README.md) · [简体中文](README.zh-CN.md) · [Español](README.es.md) · [Português (Brasil)](README.pt-BR.md) · [日本語](README.ja.md) · [Deutsch](README.de.md) · [Bahasa Indonesia](README.id.md) · [Русский](README.ru.md) · [Français](README.fr.md)

Le README anglais fait foi ; en cas de divergence, consultez l’original. Cette traduction n’implique pas une localisation de l’interface du produit.

<!-- English source: README.md at cacafd2832f7e3f8dcfc28d0d3183d1b639a7b41 (blob 293742802eb097ae91df6a2386b7aedc69194aa7). -->

![Model Router – Un seul point d’accès pour vos modèles.](assets/masthead.svg)

**[Configuration](docs/SETUP.md) · [Routage](docs/ROUTING.md) · [Tous les guides](docs/README.md)**

<p>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache%202.0-blue" alt="License: Apache 2.0" /></a>
  <a href="https://github.com/soulsteads/soulsteads-model-router/actions/workflows/rust.yml"><img src="https://github.com/soulsteads/soulsteads-model-router/actions/workflows/rust.yml/badge.svg?branch=main" alt="GitHub Actions checks" /></a>
  <a href="https://github.com/soulsteads/soulsteads-model-router/releases/latest"><img src="https://img.shields.io/github/v/release/soulsteads/soulsteads-model-router" alt="Latest GitHub release" /></a>
  <img src="https://img.shields.io/badge/rust-2024-informational?logo=rust" alt="Rust 2024" />
  <img src="https://img.shields.io/badge/status-early%20release-yellow" alt="Status: early release" />
</p>

**Une seule adresse pour tous vos modèles compatibles.**

Model Router fournit aux clients compatibles OpenAI un point d’accès stable et des noms de modèles que votre équipe peut partager. Déplacez un modèle vers un nouveau serveur sans reconfigurer chaque application ; routez les requêtes vers des backends configurés selon leurs fonctionnalités et leur capacité disponible. Les opérateurs peuvent gérer les accès et vérifier où vont les requêtes. Router transmet les requêtes, mais n’exécute pas les modèles.

**[Installer Model Router](#install-model-router) · [Voir l’éditeur de routage](#see-your-routing-policy-before-applying-it)**

<a name="see-your-routing-policy-before-applying-it"></a>

## Voir votre politique de routage avant de l’appliquer

L’éditeur visuel du code source actuel (absent du paquet v0.4.0 publié) permet de voir quelles requêtes vont vers quels modèles, de réordonner les règles, de modifier les cibles et de prévisualiser l’ordre de sélection. Validez un brouillon avant de l’exporter ; la validation ne modifie pas Router en cours d’exécution.

![Éditeur de routage visuel montrant les règles ordonnées, leurs modèles cibles et un modèle de décision local](docs/images/routing-editor.png)

*Tableau de bord Router réel issu du code source actuel (`3924f68`), avec des alias d’exemple jetables. L’éditeur visuel ne fait pas partie du paquet v0.4.0 publié.* [Voir l’aperçu du flux de routage](docs/images/routing-flow.png) · [Guide de routage](docs/ROUTING.md)

<a name="what-you-can-do"></a>

## Ce que vous pouvez faire

- **Simplifier la configuration des clients.** Fournissez un point d’accès unique aux applications compatibles OpenAI et limitez chaque clé client aux noms de modèles requis.
- **Mieux utiliser vos serveurs.** En mode géré (managed mode), acheminez les requêtes vers les backends éligibles selon les fonctionnalités déclarées et la capacité disponible.
- **Voir où vont les requêtes.** Vérifiez l’état de santé des backends, leur capacité et les délais de requêtes dans la console opérateur.

<a name="model-router-and-gateway-have-different-jobs"></a>

Router transmet les requêtes aux serveurs de modèles que vous exploitez déjà. Il ne télécharge ni n’exécute de modèles ; la compatibilité dépend du backend et de la requête. [Agent Gateway](https://github.com/soulsteads/soulsteads-agent-gateway) a un rôle différent : contrôler l’accès aux actions sur des services externes.

<a name="where-it-helps"></a>

## Quand cela vous aide

- **Déplacer un modèle sans devoir retrouver chaque application.** Votre application de chat et votre assistant de programmation utilisent tous deux `team-chat`. Lorsque vous déplacez ce modèle sur une machine plus puissante, mettez à jour la route au lieu de modifier les paramètres de chaque application.
- **Partager deux machines sans les considérer comme identiques.** Supposons qu’un serveur traite le texte et qu’un autre puisse aussi lire les images. Avec des backends compatibles configurés, une requête contenant une capture d’écran peut aller vers un serveur qui accepte les images au lieu d’échouer sur le serveur texte uniquement. Si plusieurs serveurs sont éligibles, Router peut tenir compte de la capacité disponible.
- **Comprendre pourquoi la messagerie de l’équipe semble lente.** Ouvrez la console opérateur pour vérifier si un backend est défaillant ou si tous ses créneaux de requêtes sont occupés. Vous aurez un point de départ avant de modifier les clients ou de deviner les réglages du modèle.

<a name="one-address-doesnt-mean-one-policy"></a>

## Une adresse ne signifie pas une politique unique

Un point d’accès partagé peut toujours donner des accès différents à des applications différentes. Par exemple, donnez à un client de chat général uniquement votre modèle quotidien, et à un client de programmation l’accès à un modèle de programmation distinct. Pour tester une règle de routage avant de l’utiliser, le [mode fantôme (shadow mode)](docs/ROUTING.md#shadow-mode) enregistre ce que la règle aurait choisi sans envoyer de requête à cette autre cible.

<a name="supported-routes"></a>

## Routes prises en charge

- **LLM multimodaux :** acheminez les entrées texte et image vers des modèles de vision compatibles via Chat Completions (`/v1/chat/completions`).
- **Embeddings :** acheminez les demandes d’embeddings vers des alias de modèles dédiés via `/v1/embeddings`.
- **Reconnaissance vocale (STT) :** transcrivez l’audio via `/v1/audio/transcriptions`.
- **Synthèse vocale (TTS) :** générez de l’audio parlé via `/v1/audio/speech`.
- **Modèles de décision :** utilisez un modèle configuré pour choisir parmi les cibles de routage autorisées lorsqu’aucune règle ne correspond.

Consultez le [guide de compatibilité](docs/COMPATIBILITY.md), le [guide de l’API audio](docs/AUDIO-API.md) et le [guide de routage](docs/ROUTING.md) pour la configuration et les limites.

*Fait partie de [l’infrastructure Soulsteads pour équipes d’agents](https://github.com/soulsteads/soulsteads). Utilisez Router seul avec des applications compatibles.*

<a name="before-you-start"></a>

## Avant de commencer

Le paquet publié nécessite un serveur de modèles existant pour configurer une route. Les compilations du code source actuel peuvent démarrer un Router vide et connecter un serveur de modèles plus tard. Utilisez un réseau de confiance ou une interface loopback ; n’exposez pas Router directement à Internet.

<a name="try-it"></a>

<a name="install-model-router"></a>

## Installer Model Router

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-model-router/main/install.sh | bash
```

Cette commande installe la **dernière version stable publiée de l’interface en ligne de commande** (actuellement v0.4.0) sans copie du dépôt ni Rust ; elle ne démarre pas de service. Si vous disposez déjà d’un serveur de modèles, suivez le [démarrage rapide de la version publiée](docs/SETUP.md#quickstart-with-a-release-binary) pour configurer votre première route réelle. [Homebrew et d’autres paquets](https://github.com/soulsteads/soulsteads/blob/main/docs/HOMEBREW.md) sont également disponibles.

[Choisir une version ou compiler depuis les sources](docs/SETUP.md#choose-an-installation-version).

<a name="ask-your-agent"></a><a name="set-it-up-yourself"></a>

**Pas encore de serveur de modèles ?** La configuration initiale d’un Router vide est disponible dans une compilation du code source actuel, pas dans la v0.4.0. Suivez [Connecter votre premier serveur de modèles](docs/FIRST-RUN.md) pour compiler Router, exécuter `soulsteads-router setup init DIR` et ouvrir la console locale sans point d’accès configuré. Vous pourrez enregistrer un serveur de modèles lorsqu’il sera prêt ; jusque-là, Router ne pourra pas servir de requêtes d’inférence.

<a name="guides"></a>

## Guides

- [Architecture](docs/ARCHITECTURE.md) : limites des composants publics et chemins des requêtes.
- [Configuration](docs/SETUP.md) : compilation, configuration, première requête et installateur de service.
- [Compatibilité](docs/COMPATIBILITY.md) : points d’accès, formats de requêtes pris en charge, limites.
- [Opérations](docs/OPERATIONS.md) : état, santé, échéances, rechargement et mises à jour sûres.
- [Clés](docs/KEYS.md) : stockage des vérificateurs, cycle de vie des identifiants, sauvegarde et restauration.
- [Développement](docs/DEVELOPMENT.md) : tests, limites connues des dispositifs de test et vérifications de publication.
- [Migration](docs/MIGRATION.md) : déplacer un client existant en toute sécurité, avec possibilité de retour arrière.
- [Paquet Debian](docs/DEBIAN.md) : compiler et installer le `.deb`.
- [Toute la documentation](docs/README.md) : observabilité, modes avancés et intégrations.

<a name="license-and-release-status"></a>

## Licence et état de publication

Distribué sous la [Licence Apache 2.0](LICENSE).

Il s’agit d’une version initiale. Consultez les [limites de compatibilité](docs/COMPATIBILITY.md) et vérifiez votre client, votre modèle et votre route avant de migrer les charges de travail existantes.

<!-- Soulsteads project concept and direction: Scott Glover (scottgl@gmail.com). -->
