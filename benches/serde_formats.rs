// Serialization format comparison for representative api-types wire shapes.
//
// Compares serde_json and bincode (serde-based) on the real api-types
// envelopes, and rkyv on bench-local mirrors of the same shapes: rkyv derives
// cannot be added to the production types without changing the public API
// surface (they are dev-only here, see docs/SERIALIZATION.md).
//
// Benchmarks run fixed inputs; unwrapping setup results is safe here.
#![allow(clippy::unwrap_used)]

use api_types::{ApiError, ApiListResponse, ApiResponse, PaginationMeta, ProblemDetail};
use bincode::config;
use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use rkyv::rancor::Error;

// ---------------------------------------------------------------------------
// Representative payloads
// ---------------------------------------------------------------------------

#[derive(
    Debug,
    Clone,
    PartialEq,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
struct LineItem {
    sku: String,
    quantity: u32,
    unit_price_cents: u64,
    note: Option<String>,
}

#[derive(
    Debug,
    Clone,
    PartialEq,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
struct Address {
    street: String,
    city: String,
    postal_code: String,
    country: String,
}

#[derive(
    Debug,
    Clone,
    PartialEq,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
struct Customer {
    id: u64,
    name: String,
    email: String,
    address: Address,
}

/// Nested request payload.
#[derive(
    Debug,
    Clone,
    PartialEq,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
struct CreateOrder {
    order_id: String,
    customer: Customer,
    items: Vec<LineItem>,
    coupon: Option<String>,
    total_cents: u64,
}

/// List item payload.
#[derive(
    Debug,
    Clone,
    PartialEq,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
struct Widget {
    id: u64,
    name: String,
    active: bool,
    score: f64,
    tags: Vec<String>,
}

// ---------------------------------------------------------------------------
// rkyv mirrors of the api-types envelopes
//
// Same field names and shapes. The one divergence: ApiError.details is
// Option<serde_json::Value> in production, Option<String> here, because
// serde_json::Value has no rkyv Archive impl. It is None in every measured
// payload, so the divergence is a few layout bytes, not measured data.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
struct MirroredError {
    code: String,
    message: String,
    details: Option<String>,
}

#[derive(Debug, Clone, PartialEq, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
struct MirroredPagination {
    page: u32,
    per_page: u32,
    total: u64,
    total_pages: u32,
}

#[derive(Debug, Clone, PartialEq, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
struct MirroredResponse<T> {
    success: bool,
    data: Option<T>,
    error: Option<MirroredError>,
    pagination: Option<MirroredPagination>,
}

#[derive(Debug, Clone, PartialEq, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
struct MirroredListResponse<T> {
    success: bool,
    data: Option<Vec<T>>,
    page: Option<u32>,
    per_page: Option<u32>,
    total: Option<u64>,
    total_pages: Option<u64>,
    error: Option<MirroredError>,
}

#[derive(Debug, Clone, PartialEq, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
struct MirroredProblem {
    problem_type: String,
    title: String,
    status: Option<u16>,
    detail: Option<String>,
    instance: Option<String>,
}

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

fn create_order() -> CreateOrder {
    CreateOrder {
        order_id: "ord_01HZX8K4Q9".to_string(),
        customer: Customer {
            id: 42,
            name: "Ada Lovelace".to_string(),
            email: "ada@example.com".to_string(),
            address: Address {
                street: "12 Analytical Engine Way".to_string(),
                city: "London".to_string(),
                postal_code: "EC1A 1BB".to_string(),
                country: "GB".to_string(),
            },
        },
        items: (0..5)
            .map(|i| LineItem {
                sku: format!("sku-{i:04}"),
                quantity: (i as u32) + 1,
                unit_price_cents: 1999 + (i as u64) * 250,
                note: (i % 2 == 0).then(|| "gift wrap".to_string()),
            })
            .collect(),
        coupon: Some("WELCOME10".to_string()),
        total_cents: 14_985,
    }
}

fn widgets(count: usize) -> Vec<Widget> {
    (0..count)
        .map(|i| Widget {
            id: i as u64,
            name: format!("widget-{i:04}"),
            active: i % 3 != 0,
            score: (i as f64) * 0.5,
            tags: vec![
                "hardware".to_string(),
                if i % 2 == 0 { "in-stock" } else { "backorder" }.to_string(),
            ],
        })
        .collect()
}

fn pagination() -> PaginationMeta {
    PaginationMeta {
        page: 1,
        per_page: 100,
        total: 1000,
        total_pages: 10,
    }
}

fn api_error() -> ApiError {
    ApiError::new("WIDGET_OUT_OF_STOCK", "widget 42 is backordered")
}

// ---------------------------------------------------------------------------
// Bench helpers
// ---------------------------------------------------------------------------

fn bench_json<T>(c: &mut Criterion, group: &str, value: &T)
where
    T: serde::Serialize + serde::de::DeserializeOwned,
{
    let encoded = serde_json::to_string(value).unwrap();
    eprintln!("[sizes] {group}/serde_json: {} bytes", encoded.len());
    let mut g = c.benchmark_group(format!("{group}/serde_json"));
    g.throughput(Throughput::Bytes(encoded.len() as u64));
    g.bench_function("ser", |b| {
        b.iter(|| {
            std::hint::black_box(serde_json::to_string(std::hint::black_box(value)).unwrap())
        });
    });
    g.bench_function("de", |b| {
        b.iter(|| {
            std::hint::black_box(serde_json::from_str::<T>(std::hint::black_box(&encoded)).unwrap())
        });
    });
    g.finish();
}

fn bench_bincode<T>(c: &mut Criterion, group: &str, value: &T)
where
    T: serde::Serialize + serde::de::DeserializeOwned,
{
    let encoded = bincode::serde::encode_to_vec(value, config::standard()).unwrap();
    eprintln!("[sizes] {group}/bincode: {} bytes", encoded.len());
    let mut g = c.benchmark_group(format!("{group}/bincode"));
    g.throughput(Throughput::Bytes(encoded.len() as u64));
    g.bench_function("ser", |b| {
        b.iter(|| {
            std::hint::black_box(
                bincode::serde::encode_to_vec(std::hint::black_box(value), config::standard())
                    .unwrap(),
            )
        });
    });
    g.bench_function("de", |b| {
        b.iter(|| {
            std::hint::black_box(
                bincode::serde::decode_from_slice::<T, _>(
                    std::hint::black_box(&encoded),
                    config::standard(),
                )
                .unwrap(),
            )
        });
    });
    g.finish();
}

macro_rules! bench_rkyv {
    ($c:expr, $group:expr, $ty:ty, $value:expr) => {{
        let value: $ty = $value;
        let encoded = rkyv::to_bytes::<Error>(&value).unwrap();
        eprintln!("[sizes] {}/rkyv: {} bytes", $group, encoded.len());
        let mut g = $c.benchmark_group(format!("{}/rkyv", $group));
        g.throughput(Throughput::Bytes(encoded.len() as u64));
        g.bench_function("ser", |b| {
            b.iter(|| {
                std::hint::black_box(rkyv::to_bytes::<Error>(std::hint::black_box(&value)).unwrap())
            });
        });
        g.bench_function("de", |b| {
            b.iter(|| {
                std::hint::black_box(
                    rkyv::from_bytes::<$ty, Error>(std::hint::black_box(&encoded)).unwrap(),
                )
            });
        });
        g.finish();
    }};
}

// ---------------------------------------------------------------------------
// Scenarios
// ---------------------------------------------------------------------------

fn bench_nested_request(c: &mut Criterion) {
    // Every optional envelope field is populated: serde's
    // skip_serializing_if attributes make a partially populated envelope
    // undecodable by a non-self-describing format such as bincode.
    let order = ApiResponse {
        success: true,
        data: Some(create_order()),
        error: Some(api_error()),
        pagination: Some(pagination()),
    };
    bench_json(c, "nested_request", &order);
    bench_bincode(c, "nested_request", &order);
    bench_rkyv!(
        c,
        "nested_request",
        MirroredResponse<CreateOrder>,
        MirroredResponse {
            success: true,
            data: Some(create_order()),
            error: Some(MirroredError {
                code: "WIDGET_OUT_OF_STOCK".to_string(),
                message: "widget 42 is backordered".to_string(),
                details: None,
            }),
            pagination: Some(MirroredPagination {
                page: 1,
                per_page: 100,
                total: 1000,
                total_pages: 10,
            }),
        }
    );
}

fn bench_flat_response(c: &mut Criterion) {
    let problem = ProblemDetail::new("https://api.example.com/problems/out-of-stock")
        .with_title("Out of stock")
        .with_status(409)
        .with_detail("Widget 42 has no stock left in the Berlin warehouse")
        .with_instance("/widgets/42");
    bench_json(c, "flat_response", &problem);
    bench_bincode(c, "flat_response", &problem);
    bench_rkyv!(
        c,
        "flat_response",
        MirroredProblem,
        MirroredProblem {
            problem_type: "https://api.example.com/problems/out-of-stock".to_string(),
            title: "Out of stock".to_string(),
            status: Some(409),
            detail: Some("Widget 42 has no stock left in the Berlin warehouse".to_string()),
            instance: Some("/widgets/42".to_string()),
        }
    );
}

fn bench_large_list(c: &mut Criterion) {
    let items = widgets(1000);
    let list = ApiListResponse {
        success: true,
        data: Some(items.clone()),
        page: Some(1),
        per_page: Some(100),
        total: Some(1000),
        total_pages: Some(10),
        error: Some(api_error()),
    };
    bench_json(c, "large_list", &list);
    bench_bincode(c, "large_list", &list);
    bench_rkyv!(
        c,
        "large_list",
        MirroredListResponse<Widget>,
        MirroredListResponse {
            success: true,
            data: Some(items),
            page: Some(1),
            per_page: Some(100),
            total: Some(1000),
            total_pages: Some(10),
            error: Some(MirroredError {
                code: "WIDGET_OUT_OF_STOCK".to_string(),
                message: "widget 42 is backordered".to_string(),
                details: None,
            }),
        }
    );
}

criterion_group!(
    benches,
    bench_nested_request,
    bench_flat_response,
    bench_large_list,
);
criterion_main!(benches);
