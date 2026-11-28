//! Adversary cases of story `the-routes-row-answers-the-declared-route-keys`: a client reads every route key of the
//! daemon's file from the views alone (the story's Outcome; `docs/daemon-api.md`, "Where a client reads each key of the
//! file": "A key the file does not set is absent from the row", and `wake_cost_micro_usd` is answered by
//! `wake_cost_micro_usd` on `routes` and `catalog`).
//!
//! The daemon's file accepts `wake_cost_micro_usd` on a managed route without `wake_daily_cap_micro_usd` (the wake off:
//! `runbook/src/routes.rs`, `route_of`, checks the cost against the cap only when both are set). No model is called and
//! nothing leaves loopback.

use super::default_confinement::{live, rows};
use super::model_routes::Standin;
use serde_json::json;

#[test]
fn a_managed_route_with_a_wake_cost_and_no_wake_cap_answers_its_wake_cost() {
    let gw = Standin::start(vec![
        ("GET /ready", 200, json!({"status": "ready"})),
        ("GET /v1/models", 200, json!({"object": "list", "data": [{"id": "pod-alias", "object": "model", "wires": ["chat"]}]})),
        ("GET /v1/models/pod-alias/status", 200, json!({"model": "pod-alias", "phase": "stopped"})),
    ]);
    let file = format!(
        "[gateways.pods]\nbase_url = \"{}\"\n\n[routes.pod]\ngateway = \"pods\"\nmodel = \"pod-alias\"\nkind = \"managed\"\nwake_on_submit = false\nwake_cost_micro_usd = 250021\n\n[route_policy]\ndefault = \"pod\"\n",
        gw.base_url
    );
    let l = live("adv-route-keys-cost", &[], Some(&file));
    let routes = rows(&l, "/daemon/views/routes");
    let catalog = rows(&l, "/daemon/views/catalog");
    let entry = &catalog[0]["routes"][0];
    let row = &routes[0];
    assert_eq!(row["route"], "pod", "{routes:?}");
    assert_eq!(entry["route"], "pod", "{catalog:?}");
    // the file sets wake_cost_micro_usd: the table of docs/daemon-api.md says the member wake_cost_micro_usd answers it
    assert_eq!(entry.get("wake_cost_micro_usd"), Some(&json!(250021)), "catalog: the file's wake_cost_micro_usd is not answered: {entry}");
    assert_eq!(row.get("wake_cost_micro_usd"), Some(&json!(250021)), "routes: the file's wake_cost_micro_usd is not answered: {row}");
}
