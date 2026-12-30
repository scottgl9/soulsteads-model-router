//! Optional OpenTelemetry export. Build with `--features otel` and set
//! OTEL_EXPORTER_OTLP_ENDPOINT (for example http://127.0.0.1:4317).
#[cfg(feature = "otel")]
pub(crate) fn layer<S>() -> Option<impl tracing_subscriber::Layer<S>>
where
    S: tracing::Subscriber + for<'span> tracing_subscriber::registry::LookupSpan<'span>,
{
    use opentelemetry::trace::TracerProvider as _;
    std::env::var_os("OTEL_EXPORTER_OTLP_ENDPOINT")?;
    let exporter = match opentelemetry_otlp::SpanExporter::builder()
        .with_tonic()
        .build()
    {
        Ok(exporter) => exporter,
        Err(error) => {
            // The JSON logger is not installed yet, so report on stderr.
            eprintln!("OpenTelemetry export disabled: could not build the OTLP exporter: {error}");
            return None;
        }
    };
    let provider = opentelemetry_sdk::trace::SdkTracerProvider::builder()
        .with_batch_exporter(exporter)
        .with_resource(
            opentelemetry_sdk::Resource::builder()
                .with_service_name("soulsteads-router")
                .build(),
        )
        .build();
    // Keep the provider so `shutdown` can flush spans still queued at exit.
    let provider = PROVIDER.get_or_init(|| provider);
    let tracer = provider.tracer("soulsteads-router");
    Some(tracing_opentelemetry::layer().with_tracer(tracer))
}

#[cfg(feature = "otel")]
static PROVIDER: std::sync::OnceLock<opentelemetry_sdk::trace::SdkTracerProvider> =
    std::sync::OnceLock::new();

/// Flushes and stops the span exporter. Call once, as the process exits.
#[cfg(feature = "otel")]
pub(crate) async fn shutdown() {
    if let Some(provider) = PROVIDER.get()
        && !shutdown_provider(provider.clone()).await
    {
        eprintln!("OpenTelemetry shutdown did not flush cleanly");
    }
}

#[cfg(feature = "otel")]
async fn shutdown_provider(provider: opentelemetry_sdk::trace::SdkTracerProvider) -> bool {
    // Don't block the runtime responsible for tonic I/O while waiting for
    // the SDK's bounded shutdown.
    matches!(
        tokio::task::spawn_blocking(move || provider.shutdown()).await,
        Ok(Ok(()))
    )
}

#[cfg(all(test, feature = "otel"))]
mod tests {
    use super::*;
    use opentelemetry::trace::{Span, Tracer, TracerProvider};
    use opentelemetry_sdk::{
        error::{OTelSdkError, OTelSdkResult},
        trace::{
            BatchConfigBuilder, BatchSpanProcessor, Sampler, SdkTracerProvider, SpanData,
            SpanExporter,
        },
    };
    use std::{
        sync::{Arc, Mutex},
        time::Duration,
    };

    #[derive(Debug)]
    struct RuntimeExporter {
        runtime: tokio::runtime::Handle,
        recorded: Arc<Mutex<Vec<String>>>,
    }

    impl SpanExporter for RuntimeExporter {
        async fn export(&self, batch: Vec<SpanData>) -> OTelSdkResult {
            let recorded = self.recorded.clone();
            // Like a network transport, this exporter needs the live Tokio
            // runtime to make progress. It sends no data outside the fixture.
            self.runtime
                .spawn(async move {
                    recorded
                        .lock()
                        .unwrap()
                        .extend(batch.into_iter().map(|span| span.name.into_owned()));
                })
                .await
                .map_err(|_| OTelSdkError::InternalFailure("fixture runtime unavailable".into()))
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn otel_shutdown_flushes_pending_spans_with_runtime_alive() {
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let exporter = RuntimeExporter {
            runtime: tokio::runtime::Handle::current(),
            recorded: recorded.clone(),
        };
        let processor = BatchSpanProcessor::builder(exporter)
            .with_batch_config(
                BatchConfigBuilder::default()
                    .with_scheduled_delay(Duration::from_secs(60))
                    .with_max_queue_size(64)
                    .with_max_export_batch_size(32)
                    .build(),
            )
            .build();
        let provider = SdkTracerProvider::builder()
            .with_sampler(Sampler::AlwaysOn)
            .with_span_processor(processor)
            .build();
        let mut span = provider.tracer("router-test").start("pending-fixture-span");
        assert!(span.is_recording());
        span.end();
        assert!(
            recorded.lock().unwrap().is_empty(),
            "batch must still be pending before shutdown"
        );
        assert!(shutdown_provider(provider).await);
        assert_eq!(*recorded.lock().unwrap(), ["pending-fixture-span"]);
    }
}

#[cfg(not(feature = "otel"))]
pub(crate) async fn shutdown() {}

#[cfg(not(feature = "otel"))]
pub(crate) fn layer<S>() -> Option<tracing_subscriber::fmt::Layer<S>>
where
    S: tracing::Subscriber + for<'span> tracing_subscriber::registry::LookupSpan<'span>,
{
    None
}
