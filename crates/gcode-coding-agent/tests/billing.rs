use gcode_ai::Usage;
use gcode_catalog::Pricing;
use gcode_coding_agent::billing::estimate;
use serde_json::json;

#[test]
fn partial_usage_and_unknown_rates_are_not_free() {
    let pricing: Pricing = serde_json::from_value(
        json!({"input":2,"output":8,"cache_read":0.5,"cache_write":3,"reasoning":4}),
    )
    .unwrap();
    let usage = Usage {
        input: Some(70),
        output: Some(15),
        reasoning: Some(3),
        cache_read: Some(20),
        cache_write: Some(10),
        cache_write_1h: None,
    };
    assert_eq!(
        estimate(&usage, &pricing),
        Some((140. + 96. + 12. + 10. + 30.) / 1_000_000.)
    );
    let uncached: Pricing = serde_json::from_value(json!({"input":2,"output":8})).unwrap();
    let old: Usage = serde_json::from_value(
        json!({"input":70,"output":15,"reasoning":3,"cache_read":20,"cache_write":10}),
    )
    .unwrap();
    assert_eq!(estimate(&old, &pricing), estimate(&usage, &pricing));
    assert_eq!(
        estimate(
            &Usage {
                cache_write_1h: Some(4),
                ..old
            },
            &pricing
        ),
        Some(292. / 1_000_000.)
    );
    assert_eq!(estimate(&usage, &uncached), None);
    for patch in [
        json!({"input":null}),
        json!({"output":null}),
        json!({"reasoning":16}),
    ] {
        let mut counts = serde_json::to_value(&usage).unwrap();
        counts
            .as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        assert_eq!(
            estimate(&serde_json::from_value(counts).unwrap(), &pricing),
            None
        );
    }
    let free: Pricing = serde_json::from_value(json!({"input":0,"output":0})).unwrap();
    assert_eq!(
        estimate(
            &Usage {
                input: Some(10),
                output: Some(5),
                ..Usage::default()
            },
            &free
        ),
        Some(0.0)
    );
}
