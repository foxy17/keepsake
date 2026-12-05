use pf_core::gate::InferenceGate;
use std::time::Duration;
use tokio::time::timeout;

#[tokio::test]
async fn wait_idle_blocks_while_selfie_pending() {
    let gate = InferenceGate::new();
    let g = gate.selfie_guard();
    assert_eq!(gate.pending(), 1);
    assert!(
        timeout(Duration::from_millis(100), gate.wait_idle())
            .await
            .is_err()
    );
    drop(g);
    timeout(Duration::from_millis(100), gate.wait_idle())
        .await
        .unwrap();
}

#[tokio::test]
async fn wait_idle_returns_at_once_when_idle() {
    let gate = InferenceGate::new();
    assert_eq!(gate.pending(), 0);
    timeout(Duration::from_millis(100), gate.wait_idle())
        .await
        .unwrap();
}

#[tokio::test]
async fn waiter_wakes_only_after_last_guard() {
    let gate = InferenceGate::new();
    let a = gate.selfie_guard();
    let b = gate.selfie_guard();
    assert_eq!(gate.pending(), 2);
    let waiter = {
        let gate = gate.clone();
        tokio::spawn(async move { gate.wait_idle().await })
    };
    tokio::time::sleep(Duration::from_millis(20)).await;
    drop(a);
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(!waiter.is_finished());
    drop(b);
    timeout(Duration::from_millis(500), waiter)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(gate.pending(), 0);
}
