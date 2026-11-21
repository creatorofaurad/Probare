//! Criterion benchmark for `probare_fuzz::map::build_map`.

use std::path::Path;

use criterion::Criterion;
use probare_fuzz::map::build_map;

fn bench_map_fixture(c: &mut Criterion) {
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(e) => panic!("failed to initialize tokio runtime: {e}"),
    };
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("oob_and_ext.ll");
    let fixture_str = fixture.to_string_lossy().into_owned();

    c.bench_function("probare_fuzz_map_oob_and_ext", |b| {
        b.iter(|| {
            let res = rt.block_on(build_map(&fixture_str, "vulnerable_with_ext", 2));
            assert!(res.is_ok());
        });
    });
}

fn main() {
    let mut criterion = Criterion::default().configure_from_args();
    bench_map_fixture(&mut criterion);
    criterion.final_summary();
}
