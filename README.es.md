# Soulsteads Model Router

🌐 [English](README.md) · [简体中文](README.zh-CN.md) · [Español](README.es.md) · [Português (Brasil)](README.pt-BR.md) · [日本語](README.ja.md) · [Deutsch](README.de.md) · [Bahasa Indonesia](README.id.md) · [Русский](README.ru.md) · [Français](README.fr.md)

El README en inglés es la referencia canónica; si hay discrepancias, consulta el original. Esta traducción no implica que la interfaz del producto esté localizada.

<!-- English source: README.md at cacafd2832f7e3f8dcfc28d0d3183d1b639a7b41 (blob 293742802eb097ae91df6a2386b7aedc69194aa7). -->

![Model Router: un endpoint para tus modelos.](assets/masthead.svg)

**[Configuración](docs/SETUP.md) · [Enrutamiento](docs/ROUTING.md) · [Todas las guías](docs/README.md)**

<p>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache%202.0-blue" alt="License: Apache 2.0" /></a>
  <a href="https://github.com/soulsteads/soulsteads-model-router/actions/workflows/rust.yml"><img src="https://github.com/soulsteads/soulsteads-model-router/actions/workflows/rust.yml/badge.svg?branch=main" alt="GitHub Actions checks" /></a>
  <a href="https://github.com/soulsteads/soulsteads-model-router/releases/latest"><img src="https://img.shields.io/github/v/release/soulsteads/soulsteads-model-router" alt="Latest GitHub release" /></a>
  <img src="https://img.shields.io/badge/rust-2024-informational?logo=rust" alt="Rust 2024" />
  <img src="https://img.shields.io/badge/status-early%20release-yellow" alt="Status: early release" />
</p>

**Una sola dirección para todos tus modelos compatibles.**

Model Router proporciona a los clientes compatibles con OpenAI un endpoint estable y nombres de modelo que tu equipo puede compartir. Traslada un modelo a un nuevo servidor sin reconfigurar cada aplicación; enruta solicitudes a backends configurados según sus capacidades y capacidad disponible. Los operadores pueden gestionar el acceso y comprobar adónde van las solicitudes. Router reenvía solicitudes; no ejecuta modelos.

**[Instala Model Router](#install-model-router) · [Consulta el editor de enrutamiento](#see-your-routing-policy-before-applying-it)**

<a name="see-your-routing-policy-before-applying-it"></a>

## Consulta tu política de enrutamiento antes de aplicarla

El editor visual del código fuente actual (no incluido en el paquete publicado v0.4.0) permite ver qué solicitudes llegan a qué modelos, reordenar reglas, cambiar destinos y previsualizar el orden de selección. Valida un borrador antes de exportarlo; la validación no cambia el Router en ejecución.

![Editor visual de enrutamiento que muestra las reglas ordenadas, sus modelos de destino y un modelo de decisión local](docs/images/routing-editor.png)

*Panel real de Router a partir del código fuente actual (`3924f68`), con alias de ejemplo desechables. El editor visual no está incluido en el paquete publicado v0.4.0.* [Consulta la vista previa del flujo de enrutamiento](docs/images/routing-flow.png) · [Guía de enrutamiento](docs/ROUTING.md)

<a name="what-you-can-do"></a>

## Qué puedes hacer

- **Simplifica la configuración del cliente.** Proporciona un único endpoint a las aplicaciones compatibles con OpenAI y limita cada clave de cliente a los nombres de modelo que necesita.
- **Aprovecha mejor tus servidores.** En modo gestionado, enruta las solicitudes a los backends aptos según sus capacidades declaradas y capacidad disponible.
- **Ve adónde llegan las solicitudes.** Comprueba la salud, la capacidad y los tiempos de solicitud de los backends en la consola del operador.

<a name="model-router-and-gateway-have-different-jobs"></a>

Router reenvía solicitudes a servidores de modelos que ya ejecutas. No descarga ni ejecuta modelos; la compatibilidad depende de tu backend y de la solicitud. [Agent Gateway](https://github.com/soulsteads/soulsteads-agent-gateway) cumple una función diferente: controlar el acceso a acciones de servicios externos.

<a name="where-it-helps"></a>

## En qué te ayuda

- **Traslada un modelo sin tener que recorrer todas las aplicaciones.** Tanto tu aplicación de chat como tu asistente de programación utilizan `team-chat`. Cuando traslades ese modelo a una máquina más potente, actualiza la ruta en lugar de cambiar la configuración de cada aplicación.
- **Comparte dos máquinas sin tratarlas como idénticas.** Supón que un servidor maneja texto y el otro también puede leer imágenes. Con backends compatibles configurados, una solicitud con captura de pantalla puede llegar a un servidor que acepte imágenes en lugar de fallar en el servidor que solo admite texto. Si hay más de un servidor apto, Router puede tener en cuenta la capacidad disponible.
- **Descubre por qué el chat del equipo parece lento.** Abre la consola del operador para comprobar si un backend no está saludable o si sus plazas para solicitudes están ocupadas. Tendrás un punto de partida antes de modificar clientes o adivinar qué ajustes del modelo fallan.

<a name="one-address-doesnt-mean-one-policy"></a>

## Una dirección no significa una única política

Un endpoint compartido puede seguir dando distintos accesos a distintas aplicaciones. Por ejemplo, concede a un cliente de chat general únicamente el modelo cotidiano y a un cliente de programación acceso a otro modelo de programación. Si quieres probar una regla de enrutamiento antes de usarla, el [modo sombra (shadow mode)](docs/ROUTING.md#shadow-mode) registra qué habría elegido la regla sin enviar la solicitud a esa alternativa.

<a name="supported-routes"></a>

## Rutas compatibles

- **LLM multimodales:** enruta entradas de texto e imágenes a modelos de visión compatibles mediante Chat Completions (`/v1/chat/completions`).
- **Embeddings:** enruta solicitudes de embeddings a alias de modelo específicos mediante `/v1/embeddings`.
- **Voz a texto (STT):** transcribe audio mediante `/v1/audio/transcriptions`.
- **Texto a voz (TTS):** genera audio hablado mediante `/v1/audio/speech`.
- **Modelos de decisión:** utiliza un modelo configurado para elegir entre destinos de enrutamiento autorizados cuando ninguna regla coincide.

Consulta la [guía de compatibilidad](docs/COMPATIBILITY.md), la [guía de la API de audio](docs/AUDIO-API.md) y la [guía de enrutamiento](docs/ROUTING.md) para conocer la configuración y los límites.

*Parte de la [infraestructura de equipos de agentes Soulsteads](https://github.com/soulsteads/soulsteads). Úsalo de forma independiente con aplicaciones compatibles.*

<a name="before-you-start"></a>

## Antes de empezar

El paquete publicado requiere un servidor de modelos existente para configurar una ruta. Las compilaciones del código fuente actual pueden iniciar Router vacío y conectar un servidor de modelos después. Utiliza una red de confianza o loopback; no expongas Router directamente a Internet.

<a name="try-it"></a>

<a name="install-model-router"></a>

## Instala Model Router

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-model-router/main/install.sh | bash
```

Esto instala la **CLI estable publicada más reciente** (actualmente v0.4.0), sin descargar el repositorio ni necesitar Rust; no inicia un servicio. Si ya tienes un servidor de modelos, sigue la [guía rápida de la versión publicada](docs/SETUP.md#quickstart-with-a-release-binary) para configurar tu primera ruta real. También están disponibles [Homebrew y otros paquetes](https://github.com/soulsteads/soulsteads/blob/main/docs/HOMEBREW.md).

[Elegir una versión o compilar desde el código fuente](docs/SETUP.md#choose-an-installation-version).

<a name="ask-your-agent"></a><a name="set-it-up-yourself"></a>

**¿Aún no tienes servidor de modelos?** La configuración inicial de Router vacío está disponible en una compilación del código fuente actual, no en v0.4.0. Sigue [Conecta tu primer servidor de modelos](docs/FIRST-RUN.md) para compilar Router, ejecutar `soulsteads-router setup init DIR` y abrir la consola local sin un endpoint configurado. Puedes registrar un servidor de modelos cuando esté listo; hasta entonces Router no puede servir inferencias.

<a name="guides"></a>

## Guías

- [Arquitectura](docs/ARCHITECTURE.md): límites de los componentes públicos y rutas de solicitudes.
- [Configuración](docs/SETUP.md): compilación, configuración, primera solicitud e instalador del servicio.
- [Compatibilidad](docs/COMPATIBILITY.md): endpoints, formatos de solicitud admitidos, límites.
- [Operaciones](docs/OPERATIONS.md): estado, salud, plazos, recarga y actualizaciones seguras.
- [Claves](docs/KEYS.md): almacén de verificadores, ciclo de vida de credenciales, copias de seguridad y restauración.
- [Desarrollo](docs/DEVELOPMENT.md): pruebas, limitaciones conocidas de los entornos de prueba y verificaciones de versiones.
- [Migración](docs/MIGRATION.md): traslada un cliente existente de forma segura, con reversión.
- [Paquete Debian](docs/DEBIAN.md): compila e instala el `.deb`.
- [Toda la documentación](docs/README.md): observabilidad, modos avanzados e integraciones.

<a name="license-and-release-status"></a>

## Licencia y estado de la versión

Distribuido bajo la [Licencia Apache 2.0](LICENSE).

Se trata de una versión inicial. Revisa los [límites de compatibilidad](docs/COMPATIBILITY.md) y verifica tu cliente, modelo y ruta antes de migrar cargas de trabajo existentes.

<!-- Soulsteads project concept and direction: Scott Glover (scottgl@gmail.com). -->
