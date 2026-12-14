use gcode_catalog::{Catalog, Pricing, Usage};
use std::{fs, path::PathBuf, time::Instant};

struct Directory(PathBuf);
impl Directory {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "gcode-catalog-{}-{}",
            std::process::id(),
            std::thread::current().name().unwrap()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn offline_seed_recovery_and_warm_lookups() {
    let dir = Directory::new();
    let start = Instant::now();
    let catalog = Catalog::open(&dir.0).unwrap();
    eprintln!("cold {:?}", start.elapsed());
    let mut samples = Vec::new();
    for _ in 0..1000 {
        let start = Instant::now();
        let model = catalog
            .lookup("vendor/deepseek-v4-pro:free", "https://api.deepseek.com")
            .unwrap();
        samples.push(start.elapsed());
        assert_eq!(model.provider, "deepseek");
        assert!(model.context_window > 0);
        assert!(model.pricing.is_some());
    }
    samples.sort();
    eprintln!(
        "p50 {:?} p95 {:?} max {:?}",
        samples[500], samples[950], samples[999]
    );
    assert!(catalog.lookup("no-such-model", "").is_none());
    let path = dir.0.join("models-dev.json");
    fs::write(&path, "{}").unwrap();
    let restored = Catalog::open(&dir.0).unwrap();
    assert!(restored.lookup("deepseek-v4-pro", "").is_some());
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert!(Catalog::open(&dir.0).is_err());
    assert!(path.is_dir());
}

#[test]
fn matches_deterministically_without_overriding_full_ids() {
    let dir = Directory::new();
    fs::write(dir.0.join("models-dev.json"),r#"{
 "b":{"api":"https://b.example.com/v1","models":{"bkey":{"id":"m","limit":{"context":1}}}},
 "a":{"models":{"akey":{"id":"m","canonical_model_id":"canonical","limit":{"context":2,"output":1},"reasoning_options":[{"type":"effort","values":["high","low"]}],"modalities":{"input":["image"]},"cost":{"input":0,"output":2}}}}
 }"#).unwrap();
    let catalog = Catalog::open(&dir.0).unwrap();
    let a = catalog.lookup("m", "").unwrap();
    assert_eq!(a.provider, "a");
    assert_eq!(a.reasoning_levels, ["low", "high"]);
    assert_eq!(a.input_types, ["text", "image"]);
    assert_eq!(catalog.lookup("canonical", "").unwrap().provider, "a");
    assert_eq!(
        catalog
            .lookup("m", "https://b.example.com/custom")
            .unwrap()
            .provider,
        "b"
    );
    assert_eq!(
        catalog
            .lookup("a/m", "https://b.example.com/custom")
            .unwrap()
            .provider,
        "a"
    );
    assert_eq!(
        a.cost_usd(Usage {
            input: 2,
            ..Usage::default()
        }),
        Some(0.)
    );
    assert_eq!(
        a.cost_usd(Usage {
            cache_read: 2,
            ..Usage::default()
        }),
        None
    );
}

#[test]
fn explicit_default_ports_choose_the_matching_price_and_capabilities() {
    let dir = Directory::new();
    let path = dir.0.join("models-dev.json");
    let data = r#"{
        "a":{"api":"https://example.org/v1","models":{
            "shared":{"id":"shared","limit":{"context":5000},"cost":{"input":1}}
        }},
        "b":{"api":"https://example.org:443/v1","models":{
            "shared":{"id":"shared","limit":{"context":9000},"cost":{"input":3},
                      "modalities":{"input":["image","text"]}}
        }}
    }"#;
    fs::write(&path, data).unwrap();
    let catalog = Catalog::open(&dir.0).unwrap();
    for (url, provider, context, input, types) in [
        ("https://example.org/v1", "a", 5000, 1., &["text"][..]),
        (
            "https://EXAMPLE.org:443/v1/chat/completions#",
            "b",
            9000,
            3.,
            &["text", "image"][..],
        ),
    ] {
        let model = catalog.lookup("shared", url).unwrap();
        assert_eq!(model.provider, provider);
        assert_eq!(model.context_window, context);
        assert_eq!(model.input_types, types);
        assert_eq!(
            model.cost_usd(Usage {
                input: 1_000_000,
                ..Usage::default()
            }),
            Some(input)
        );
    }
}

#[test]
fn incomplete_optional_metadata_does_not_discard_other_models() {
    let dir = Directory::new();
    let path = dir.0.join("models-dev.json");
    let data = r#"{
        "empty":{},
        "p":{"models":{
            "limited":{"id":"limited","limit":{"output":128},"modalities":{"output":["text"]}},
            "no_limits":{"id":"no_limits","cost":{"input":2.5}},
            "full":{"id":"full","limit":{"context":4096,"output":512},"cost":{"output":4}}
        }}
    }"#;
    fs::write(&path, data).unwrap();
    let catalog = Catalog::open(&dir.0).unwrap();
    let partial = catalog.lookup("limited", "").unwrap();
    assert_eq!((partial.context_window, partial.max_output), (0, 128));
    assert_eq!(partial.input_types, ["text"]);
    let unbounded = catalog.lookup("no_limits", "").unwrap();
    assert_eq!((unbounded.context_window, unbounded.max_output), (0, 0));
    let full = catalog.lookup("full", "").unwrap();
    assert_eq!((full.context_window, full.max_output), (4096, 512));
    assert_eq!(
        full.cost_usd(Usage {
            output: 250_000,
            ..Usage::default()
        }),
        Some(1.)
    );
    assert_eq!(fs::read_to_string(path).unwrap(), data);
}

#[test]
fn context_tiers_and_reasoning_are_accounted_once() {
    let p:Pricing=serde_json::from_str(r#"{"input":1,"output":4,"cache_read":0.5,"cache_write":2,"reasoning":3,"tiers":[{"tier":{"type":"context","size":256000},"input":2,"output":8}],"context_over_200k":{"input":99}}"#).unwrap();
    let usage = Usage {
        input: 254000,
        output: 1000,
        reasoning: 1000,
        cache_read: 1000,
        cache_write: 1000,
        cache_write_1h: 0,
    };
    assert_eq!(p.cost_usd(usage), Some(0.2635));
    assert_eq!(
        p.cost_usd(Usage {
            input: 255000,
            cache_write_1h: 500,
            ..usage
        }),
        Some(524_500.0 / 1_000_000.0)
    );
    assert_eq!(
        p.cost_usd(Usage {
            cache_write_1h: 1001,
            ..usage
        }),
        None
    );
    assert_eq!(
        p.cost_usd(Usage {
            input: 255000,
            ..usage
        }),
        Some(523_500.0 / 1_000_000.0)
    );
}

#[tokio::test]
#[ignore = "requires models.dev"]
async fn live_refresh() {
    let dir = Directory::new();
    let catalog = Catalog::open(&dir.0).unwrap();
    assert!(catalog.refresh_if_due().await.unwrap());
    let reopened = Catalog::open(&dir.0).unwrap();
    assert!(!reopened.refresh_if_due().await.unwrap());
    assert!(reopened.lookup("gpt-5", "").is_some());
}

#[tokio::test]
async fn failed_refresh_state_write_keeps_cache_and_avoids_retries() {
    let dir = Directory::new();
    let catalog = Catalog::open(&dir.0).unwrap();
    let state = dir.0.join("models-dev-state.json");
    fs::remove_file(&state).unwrap();
    fs::create_dir(&state).unwrap();
    assert!(catalog.refresh_if_due().await.is_err());
    assert!(!catalog.refresh_if_due().await.unwrap());
    assert!(catalog.lookup("deepseek-v4-pro", "").is_some());
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
}
#[test]
fn tool_support_uses_the_same_provider_alias_and_site_as_metadata() {
    let dir = Directory::new();
    fs::write(
        dir.0.join("models-dev.json"),
        r#"{
            "a":{"models":{"m":{"id":"m","tool_call":true},"unknown":{"id":"unknown"}}},
            "b":{"api":"https://b.example.com/v1","models":{"m":{"id":"m","canonical_model_id":"canon","tool_call":false}}}
        }"#,
    )
    .unwrap();
    let catalog = Catalog::open(&dir.0).unwrap();
    let site = "https://b.example.com/custom#";
    assert_eq!(catalog.lookup("m", site).unwrap().provider, "b");
    assert_eq!(catalog.tool_call("m", site), Some(false));
    assert_eq!(catalog.tool_call("canon", ""), Some(false));
    assert_eq!(catalog.tool_call("b/m", ""), Some(false));
    assert_eq!(catalog.tool_call("vendor/m:free", site), Some(false));
    assert_eq!(catalog.tool_call("m", ""), Some(true));
    assert_eq!(catalog.tool_call("unknown", site), None);
    assert_eq!(catalog.tool_call("absent", site), None);
}
