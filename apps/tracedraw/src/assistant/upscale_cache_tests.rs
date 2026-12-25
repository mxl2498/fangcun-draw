use super::*;

const SERVICE: &str = "fictional-orchid-service";
const MODEL: &str = "imaginary-finch-model";
const MODEL_VERSION: &str = "mock-release-2051";
const PARAMS: &[u8] = b"texture=synthetic-moonstone";
const SOURCE: [u8; 32] = [0x31; 32];
const OUTPUT: [u8; 32] = [0x72; 32];

fn request(factor: u32) -> Key {
    Key::new(SERVICE, SOURCE, MODEL, MODEL_VERSION, factor, PARAMS, None).unwrap()
}

#[test]
fn identifiers_are_required_and_scale_limits_are_inclusive() {
    for (service, model, version) in [("", MODEL, MODEL_VERSION), (SERVICE, "", MODEL_VERSION), (SERVICE, MODEL, "")] {
        assert!(Key::new(service, SOURCE, model, version, 4, PARAMS, None).is_none());
    }
    for factor in [0, 1, 17, u32::MAX] {
        assert!(Key::new(SERVICE, SOURCE, MODEL, MODEL_VERSION, factor, PARAMS, None).is_none());
    }
    for factor in 2..=16 {
        assert!(Key::new(SERVICE, SOURCE, MODEL, MODEL_VERSION, factor, PARAMS, None).is_some());
    }
}

#[test]
fn every_request_field_selects_an_independent_entry() {
    let mut cache = Cache::default();
    let keys = [
        request(4),
        Key::new("mock-birch", SOURCE, MODEL, MODEL_VERSION, 4, PARAMS, None).unwrap(),
        Key::new(SERVICE, [0x32; 32], MODEL, MODEL_VERSION, 4, PARAMS, None).unwrap(),
        Key::new(SERVICE, SOURCE, "mock-tern", MODEL_VERSION, 4, PARAMS, None).unwrap(),
        Key::new(SERVICE, SOURCE, MODEL, "mock-next", 4, PARAMS, None).unwrap(),
        request(5),
        Key::new(SERVICE, SOURCE, MODEL, MODEL_VERSION, 4, b"\0\xff", None).unwrap(),
        Key::new(SERVICE, SOURCE, MODEL, MODEL_VERSION, 4, PARAMS, Some([0; 32])).unwrap(),
        Key::new(SERVICE, SOURCE, MODEL, MODEL_VERSION, 4, PARAMS, Some([1; 32])).unwrap(),
    ];
    for key in keys {
        assert_eq!(cache.lookup(key), Decision::Miss);
        assert!(cache.reserve(key).is_some());
    }
    assert!(cache.complete(cache.attempt(request(4)).unwrap(), OUTPUT, Billing::Charged));
    for key in &keys[1..] {
        assert_eq!(cache.lookup(*key), Decision::Hold(Billing::Unknown));
    }
}

#[test]
fn identical_concatenations_preserve_model_and_version_boundaries() {
    let mut cache = Cache::default();
    for (model, version) in [("finch", "123"), ("finch1", "23"), ("finch12", "3")] {
        let key = Key::new(SERVICE, SOURCE, model, version, 4, PARAMS, None).unwrap();
        assert!(cache.reserve(key).is_some());
    }
}

#[test]
fn a_miss_cannot_be_completed_reconciled_or_invalidated() {
    let mut cache = Cache::default();
    let key = request(4);
    let absent = Cache::default().reserve(key).unwrap();
    assert!(!cache.complete(absent, OUTPUT, Billing::Charged));
    assert!(!cache.reconcile(absent, Billing::Charged));
    assert!(!cache.invalidate(absent));
    assert_eq!(cache.lookup(key), Decision::Miss);
}

#[test]
fn pending_and_cached_requests_trigger_only_one_mock_submission() {
    let mut cache = Cache::default();
    let mut calls = 0;
    let mut submit = |cache: &mut Cache| {
        if cache.reserve(request(4)).is_some() {
            calls += 1;
        }
    };
    submit(&mut cache);
    assert_eq!(cache.lookup(request(4)), Decision::Hold(Billing::Unknown));
    submit(&mut cache);
    assert!(cache.complete(cache.attempt(request(4)).unwrap(), OUTPUT, Billing::Charged));
    submit(&mut cache);
    assert_eq!(calls, 1);
    assert!(!cache.complete(cache.attempt(request(4)).unwrap(), [9; 32], Billing::Uncharged));
    assert_eq!(cache.lookup(request(4)), Decision::Hit(OUTPUT, Billing::Charged));
}

#[test]
fn unknown_hit_keeps_its_result_when_billing_is_settled() {
    let mut cache = Cache::default();
    let key = request(4);
    assert!(cache.reserve(key).is_some());
    assert!(cache.complete(cache.attempt(key).unwrap(), OUTPUT, Billing::Unknown));
    assert_eq!(cache.lookup(key), Decision::Hit(OUTPUT, Billing::Unknown));
    assert!(cache.reserve(key).is_none());
    assert!(!cache.complete(cache.attempt(key).unwrap(), [9; 32], Billing::Charged));
    assert!(!cache.reconcile(cache.attempt(key).unwrap(), Billing::Unknown));
    assert!(cache.reconcile(cache.attempt(key).unwrap(), Billing::Charged));
    assert!(!cache.reconcile(cache.attempt(key).unwrap(), Billing::Charged));
    assert!(!cache.reconcile(cache.attempt(key).unwrap(), Billing::Unknown));
    assert!(!cache.reconcile(cache.attempt(key).unwrap(), Billing::Uncharged));
    assert_eq!(cache.lookup(key), Decision::Hit(OUTPUT, Billing::Charged));
}

#[test]
fn uncharged_hit_requires_invalidation_before_retry() {
    let mut cache = Cache::default();
    let key = request(4);
    let first = cache.reserve(key).unwrap();
    assert!(cache.complete(first, OUTPUT, Billing::Uncharged));
    assert!(!cache.reconcile(first, Billing::Charged));
    assert!(cache.reserve(key).is_none());
    assert_eq!(cache.lookup(key), Decision::Hit(OUTPUT, Billing::Uncharged));
    assert!(cache.invalidate(first));
    assert_eq!(cache.lookup(key), Decision::Miss);
    assert!(!cache.complete(first, OUTPUT, Billing::Charged));
    assert!(cache.reserve(key).is_some());
    assert_eq!(cache.lookup(key), Decision::Hold(Billing::Unknown));
}

#[test]
fn only_confirmed_nonpayment_releases_a_resultless_reservation() {
    let mut cache = Cache::default();
    let paid = request(2);
    let free = request(3);
    assert!(cache.reserve(paid).is_some());
    assert!(cache.reserve(free).is_some());
    assert!(cache.reconcile(cache.attempt(paid).unwrap(), Billing::Charged));
    assert!(!cache.reconcile(cache.attempt(paid).unwrap(), Billing::Uncharged));
    assert_eq!(cache.lookup(paid), Decision::Hold(Billing::Charged));
    assert!(cache.reserve(paid).is_none());
    assert!(cache.reconcile(cache.attempt(free).unwrap(), Billing::Uncharged));
    assert_eq!(cache.lookup(free), Decision::Miss);
    assert!(cache.reserve(free).is_some());
    assert!(cache.reserve(free).is_none());
}

#[test]
fn invalidation_preserves_holds_and_rejects_late_results_even_after_restore() {
    let mut cache = Cache::default();
    let pending_bill = request(4);
    let paid = request(8);
    assert!(cache.reserve(pending_bill).is_some());
    assert!(cache.complete(cache.attempt(pending_bill).unwrap(), OUTPUT, Billing::Unknown));
    assert!(cache.reserve(paid).is_some());
    assert!(cache.complete(cache.attempt(paid).unwrap(), OUTPUT, Billing::Charged));
    assert!(cache.invalidate(cache.attempt(pending_bill).unwrap()));
    assert!(cache.invalidate(cache.attempt(paid).unwrap()));

    let check_holds = |cache: &mut Cache| {
        for key in [pending_bill, paid] {
            assert!(cache.reserve(key).is_none());
            assert!(!cache.complete(cache.attempt(key).unwrap(), [9; 32], Billing::Uncharged));
        }
        assert_eq!(cache.lookup(pending_bill), Decision::Hold(Billing::Unknown));
        assert_eq!(cache.lookup(paid), Decision::Hold(Billing::Charged));
        assert!(!cache.reconcile(cache.attempt(paid).unwrap(), Billing::Uncharged));
    };
    check_holds(&mut cache);
    let mut restored = Cache::restore(&cache.export().unwrap()).unwrap();
    check_holds(&mut restored);
    assert!(restored.reconcile(restored.attempt(pending_bill).unwrap(), Billing::Uncharged));
    assert_eq!(restored.lookup(pending_bill), Decision::Miss);
    assert!(restored.reserve(pending_bill).is_some());
}

#[test]
fn round_trip_preserves_hits_and_pending_work_without_request_text() {
    let mut cache = Cache::default();
    assert!(cache.reserve(request(2)).is_some());
    assert!(cache.reserve(request(4)).is_some());
    assert!(cache.complete(cache.attempt(request(4)).unwrap(), OUTPUT, Billing::Charged));
    let bytes = cache.export().unwrap();
    for text in [SERVICE.as_bytes(), MODEL.as_bytes(), MODEL_VERSION.as_bytes(), PARAMS] {
        assert!(!bytes.windows(text.len()).any(|window| window == text));
    }
    let mut restored = Cache::restore(&bytes).unwrap();
    assert_eq!(restored.lookup(request(4)), Decision::Hit(OUTPUT, Billing::Charged));
    assert!(restored.reserve(request(4)).is_none());
    assert_eq!(restored.lookup(request(2)), Decision::Hold(Billing::Unknown));
    assert!(restored.reserve(request(2)).is_none());
    assert_eq!(restored.lookup(request(8)), Decision::Miss);
}

#[test]
fn restore_rejects_empty_garbage_and_truncated_snapshots() {
    assert!(Cache::restore(&[]).is_err());
    assert!(Cache::restore(b"\xff\0not-a-cache").is_err());
    let mut cache = Cache::default();
    assert!(cache.reserve(request(4)).is_some());
    assert!(cache.complete(cache.attempt(request(4)).unwrap(), OUTPUT, Billing::Charged));
    let bytes = cache.export().unwrap();
    assert!(Cache::restore(&bytes[..bytes.len() / 2]).is_err());
}

#[test]
fn late_callbacks_cannot_settle_a_retry_after_restart() {
    let mut cache = Cache::default();
    let key = request(4);
    let old = cache.reserve(key).unwrap();
    assert!(cache.reconcile(old, Billing::Uncharged));
    let mut restored = Cache::restore(&cache.export().unwrap()).unwrap();
    let current = restored.reserve(key).unwrap();
    assert_ne!(old.serial, current.serial);
    assert!(!restored.complete(old, [9; 32], Billing::Charged));
    assert!(!restored.reconcile(old, Billing::Uncharged));
    assert!(!restored.invalidate(old));
    assert_eq!(restored.lookup(key), Decision::Hold(Billing::Unknown));
    assert!(restored.complete(current, OUTPUT, Billing::Charged));
    assert_eq!(restored.lookup(key), Decision::Hit(OUTPUT, Billing::Charged));
}

#[test]
fn restore_rejects_duplicate_entries_unknown_fields_and_invalid_serials() {
    let mut cache = Cache::default();
    cache.reserve(request(4)).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&cache.export().unwrap()).unwrap();
    let mut duplicate = saved.clone();
    duplicate["entries"].as_array_mut().unwrap().push(saved["entries"][0].clone());
    let mut unknown = saved.clone();
    unknown["entries"][0]["unexpected"] = true.into();
    let mut future = saved;
    future["last_serial"] = 0u64.into();
    for invalid in [duplicate, unknown, future] {
        assert!(Cache::restore(&serde_json::to_vec(&invalid).unwrap()).is_err());
    }
}

#[test]
fn full_cache_preserves_unresolved_holds() {
    let mut cache = Cache::default();
    let key = request(4);
    cache.reserve(key).unwrap();
    for i in 1..MAX_ENTRIES {
        let next = Key::new(SERVICE, SOURCE, MODEL, MODEL_VERSION, 4, &i.to_le_bytes(), None).unwrap();
        cache.reserve(next).unwrap();
    }
    assert!(cache.reserve(request(8)).is_none());
    let restored = Cache::restore(&cache.export().unwrap()).unwrap();
    assert_eq!(restored.lookup(key), Decision::Hold(Billing::Unknown));
}

#[test]
fn reopening_an_older_snapshot_rejects_same_serial_callbacks() {
    let key = request(4);
    let mut cache = Cache::default();
    let saved = cache.export().unwrap();
    let old = cache.reserve(key).unwrap();
    let mut reopened = Cache::restore(&saved).unwrap();
    let fresh = reopened.reserve(key).unwrap();
    assert_eq!(old.serial, fresh.serial);
    assert!(!reopened.complete(old, OUTPUT, Billing::Charged));
    assert!(!reopened.reconcile(old, Billing::Uncharged));
    assert!(!reopened.invalidate(old));
    assert!(reopened.complete(fresh, OUTPUT, Billing::Charged));
}

#[test]
fn retry_in_the_same_session_rejects_the_first_attempt() {
    let key = request(4);
    let mut cache = Cache::default();
    let old = cache.reserve(key).unwrap();
    assert!(cache.reconcile(old, Billing::Uncharged));
    let fresh = cache.reserve(key).unwrap();
    assert!(!cache.complete(old, OUTPUT, Billing::Charged));
    assert!(!cache.reconcile(old, Billing::Uncharged));
    assert!(!cache.invalidate(old));
    assert!(cache.complete(fresh, OUTPUT, Billing::Charged));
}
