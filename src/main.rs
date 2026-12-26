use std::env;

use dotenv::dotenv;
use opentelemetry::global;
use opentelemetry_sdk::propagation::TraceContextPropagator;
use tonic::transport::Server;
use tracing::info;
use tracing_opentelemetry::OpenTelemetrySpanExt;
use tracing_subscriber::prelude::*;

use crate::geofancy_server::GeofancyImpl;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let _ = dotenv();

    let _sentry = sentry::init((
        std::env::var("SENTRY_DSN").unwrap_or_default(),
        sentry::ClientOptions {
            release: sentry::release_name!(),
            ..Default::default()
        },
    ));

    let _tracer_provider = init_tracing("geofancy-rs");

    let grpc_uri = env::var("GRPC_SERVER_URI")?;

    let handler = GeofancyImpl {};

    let addr = &grpc_uri.parse().unwrap();
    let new_service = geofancy::geofancy_service_server::GeofancyServiceServer::with_interceptor(
        handler,
        trace_interceptor,
    );

    info!("listening on {:?}", addr);

    Server::builder()
        .add_service(new_service)
        .serve(*addr)
        .await?;

    Ok(())
}

fn trace_interceptor(req: tonic::Request<()>) -> Result<tonic::Request<()>, tonic::Status> {
    let parent_cx = global::get_text_map_propagator(|propagator| {
        propagator.extract(&MetadataExtractor(req.metadata()))
    });
    let span = tracing::Span::current();
    let _ = span.set_parent(parent_cx);
    Ok(req)
}

struct MetadataExtractor<'a>(&'a tonic::metadata::MetadataMap);

impl opentelemetry::propagation::Extractor for MetadataExtractor<'_> {
    fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).and_then(|v| v.to_str().ok())
    }

    fn keys(&self) -> Vec<&str> {
        self.0
            .keys()
            .filter_map(|k| match k {
                tonic::metadata::KeyRef::Ascii(key) => Some(key.as_str()),
                _ => None,
            })
            .collect()
    }
}

fn init_tracing(service_name: &'static str) -> opentelemetry_sdk::trace::SdkTracerProvider {
    use opentelemetry::trace::TracerProvider as _;
    use opentelemetry_otlp::WithExportConfig;

    let endpoint = std::env::var("OTLP_ENDPOINT")
        .unwrap_or_else(|_| "http://jaegertracing:4317".to_string());

    let exporter = opentelemetry_otlp::SpanExporter::builder()
        .with_tonic()
        .with_endpoint(endpoint)
        .build()
        .expect("OTLP exporter init failed");

    let provider = opentelemetry_sdk::trace::SdkTracerProvider::builder()
        .with_batch_exporter(exporter)
        .with_resource(
            opentelemetry_sdk::Resource::builder()
                .with_service_name(service_name)
                .build(),
        )
        .build();

    global::set_tracer_provider(provider.clone());
    global::set_text_map_propagator(TraceContextPropagator::new());
    let tracer = provider.tracer(service_name);

    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with(tracing_subscriber::fmt::layer())
        .with(sentry::integrations::tracing::layer())
        .with(tracing_opentelemetry::layer().with_tracer(tracer))
        .init();

    provider
}

mod geofancy;
mod geofancy_server;
mod tile38_client;
