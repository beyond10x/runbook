//! The route keys of the daemon's `runbook.toml` as the API answers them (story
//! `the-routes-row-answers-the-declared-route-keys`; `docs/daemon-api.md`, "Where a client reads each key of the file"):
//! a client that has the daemon API alone reads every key a route and a gateway take from the views `routes` and
//! `catalog`, and no view, MCP tool or command answers a token, a token file's content or its path.
//!
//! The daemon is `runbook serve` on a loopback port of its own; its gateways are stand-ins on loopback ports of the
//! test's own that answer `GET` requests from a table. No model is called and nothing leaves loopback. Each token is a
//! string the case invents.

use super::default_confinement::{live, rows, Live};
use super::http::{exits_within, send};
use super::model_routes::Standin;
use super::openapi;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

const BIN: &str = env!("CARGO_BIN_EXE_runbook");

/// The gateways of the file, each with a token of its own: the lone `[gateway]` (the gateway `default`), `pods`, and
/// `spare`, which no route names.
const GATEWAYS: [(&str, &str); 3] = [("default", "rk-tok-default-7c1e93a5d2"), ("pods", "rk-tok-pods-4b8f2e6a01"), ("spare", "rk-tok-spare-9d3a5c7e48")];
/// The address of the gateway `spare`: nothing listens there and no route sends to it.
const SPARE_URL: &str = "http://127.0.0.1:9/spare-prefix";

/// The gateway `default`: the hosted `claude-alias` and the local `gemma-alias`.
fn gateway_default() -> Standin {
    Standin::start(vec![
        ("GET /ready", 200, json!({"status": "ready"})),
        ("GET /v1/models", 200, json!({"object": "list", "data": [{"id": "claude-alias", "object": "model", "wires": ["messages"]}, {"id": "gemma-alias", "object": "model", "wires": ["chat"]}]})),
    ])
}

/// The gateway `pods`: three managed models, each on a stopped pod.
fn gateway_pods() -> Standin {
    let ids = ["qwen-alias", "llama-alias", "bare-alias"];
    let lines: Vec<String> = ids.iter().map(|id| format!("GET /v1/models/{id}/status")).collect();
    let mut table = vec![
        ("GET /ready", 200, json!({"status": "ready"})),
        ("GET /v1/models", 200, json!({"object": "list", "data": ids.iter().map(|id| json!({"id": id, "object": "model", "wires": ["chat"]})).collect::<Vec<_>>()})),
    ];
    for (line, id) in lines.iter().zip(ids) {
        table.push((line.as_str(), 200, json!({"model": id, "phase": "stopped"})));
    }
    Standin::start(table)
}

/// The token file of each gateway: a file of its own name holding the gateway's token.
fn token_files(dir: &Path) -> Vec<PathBuf> {
    GATEWAYS
        .iter()
        .map(|(name, token)| {
            let file = dir.join(format!("secret-{name}")).join(format!("rk-token-file-{name}"));
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, format!("{token}\n")).unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
            file
        })
        .collect()
}

/// One declared route: its name and its keys as the file writes them.
struct Declared {
    name: &'static str,
    keys: Value,
}

/// The routes of the file, every key a route of its kind takes set to a value of its own: the hosted `claude` and the
/// local `gemma` on `default`; on `pods` the managed `qwen` (its wake on), `llama` (its wake off) and `bare` (no wake key).
fn declared() -> Vec<Declared> {
    vec![
        Declared { name: "bare", keys: json!({"gateway": "pods", "model": "bare-alias", "kind": "managed"}) },
        Declared {
            name: "claude",
            keys: json!({"gateway": "default", "model": "claude-alias", "kind": "hosted", "start_wait_seconds": 31, "price_in_micro_usd_per_mtok": 3000001, "price_out_micro_usd_per_mtok": 15000002, "daily_cap_micro_usd": 50000003, "daily_max_llm_calls": 204}),
        },
        Declared { name: "gemma", keys: json!({"gateway": "default", "model": "gemma-alias", "kind": "local", "start_wait_seconds": 25, "daily_max_llm_calls": 306}) },
        Declared {
            name: "llama",
            keys: json!({"gateway": "pods", "model": "llama-alias", "kind": "managed", "start_wait_seconds": 307, "price_in_micro_usd_per_mtok": 8, "price_out_micro_usd_per_mtok": 9, "daily_cap_micro_usd": 7000010, "daily_max_llm_calls": 511, "wake_on_submit": false, "wake_daily_cap_micro_usd": 4000012, "wake_cost_micro_usd": 200013, "price_per_hour_micro_usd": 900014}),
        },
        Declared {
            name: "qwen",
            keys: json!({"gateway": "pods", "model": "qwen-alias", "kind": "managed", "start_wait_seconds": 615, "price_in_micro_usd_per_mtok": 116, "price_out_micro_usd_per_mtok": 217, "daily_cap_micro_usd": 9000018, "daily_max_llm_calls": 419, "wake_on_submit": true, "wake_daily_cap_micro_usd": 5000020, "wake_cost_micro_usd": 250021, "price_per_hour_micro_usd": 1200022}),
        },
    ]
}

fn toml_value(v: &Value) -> String {
    match v {
        Value::String(s) => format!("\"{s}\""),
        other => other.to_string(),
    }
}

/// The daemon's file: the three gateways with their token files, the routes of [`declared`] and a policy.
fn file(default_url: &str, pods_url: &str, tokens: &[PathBuf]) -> String {
    let mut text = format!("[gateway]\nbase_url = \"{default_url}\"\ntoken_file = \"{}\"\n\n", tokens[0].display());
    text.push_str(&format!("[gateways.pods]\nbase_url = \"{pods_url}\"\ntoken_file = \"{}\"\n\n", tokens[1].display()));
    text.push_str(&format!("[gateways.spare]\nbase_url = \"{SPARE_URL}\"\ntoken_file = \"{}\"\n\n", tokens[2].display()));
    for d in declared() {
        text.push_str(&format!("[routes.{}]\n", d.name));
        for (k, v) in d.keys.as_object().unwrap() {
            text.push_str(&format!("{k} = {}\n", toml_value(v)));
        }
        text.push('\n');
    }
    text.push_str("[route_policy]\ndefault = \"claude\"\nclassifier = \"claude\"\n");
    text
}

struct Setup {
    l: Live,
    default_url: String,
    pods_url: String,
    tokens: Vec<PathBuf>,
    _gateways: (Standin, Standin),
}

fn setup(tag: &str) -> Setup {
    let (a, b) = (gateway_default(), gateway_pods());
    let dir = super::state::scratch(&format!("{tag}-files"));
    let tokens = token_files(&dir);
    let l = live(tag, &[], Some(&file(&a.base_url, &b.base_url, &tokens)));
    Setup { l, default_url: a.base_url.clone(), pods_url: b.base_url.clone(), tokens, _gateways: (a, b) }
}

fn by_route<'a>(rows: &'a [Value], name: &str) -> &'a Value {
    rows.iter().find(|r| r["route"] == name).unwrap_or_else(|| panic!("no row of {name}: {rows:?}"))
}

fn catalog_row(l: &Live) -> Value {
    let rows = rows(l, "/daemon/views/catalog");
    assert_eq!(rows.len(), 1, "{rows:?}");
    openapi::check_row("Catalog", &rows[0]);
    rows[0].clone()
}

#[test]
fn every_route_key_of_the_file_is_read_from_the_views_routes_and_catalog_alone() {
    let s = setup("route-keys-all");
    let routes = rows(&s.l, "/daemon/views/routes");
    routes.iter().for_each(|r| openapi::check_row("Routes", r));
    let catalog = catalog_row(&s.l);
    let listed = catalog["routes"].as_array().unwrap().clone();

    let names: Vec<&str> = routes.iter().map(|r| r["route"].as_str().unwrap()).collect();
    assert_eq!(names, ["bare", "claude", "gemma", "llama", "qwen"], "the route names");
    for d in declared() {
        let (row, entry) = (by_route(&routes, d.name), by_route(&listed, d.name));
        let k = &d.keys;
        for (what, r) in [("routes", row), ("catalog", entry)] {
            assert_eq!(r["gateway"], k["gateway"], "{what} {}: gateway {r}", d.name);
            assert_eq!(r["alias"], k["model"], "{what} {}: alias is the file's model {r}", d.name);
            assert_eq!(r["kind"], k["kind"], "{what} {}: kind {r}", d.name);
            // a key the file does not set is absent from the row, as is every member that does not apply
            for (member, key) in [
                ("start_wait_seconds", "start_wait_seconds"),
                ("daily_cap_micro_usd", "daily_cap_micro_usd"),
                ("daily_max_llm_calls", "daily_max_llm_calls"),
                ("wake_on_submit", "wake_on_submit"),
                ("wake_cap_micro_usd", "wake_daily_cap_micro_usd"),
                ("wake_cost_micro_usd", "wake_cost_micro_usd"),
            ] {
                assert_eq!(r.get(member), k.get(key), "{what} {}: {member} answers {key} {r}", d.name);
            }
        }
        // the prices are the catalog's: the row of routes names none
        for key in ["price_in_micro_usd_per_mtok", "price_out_micro_usd_per_mtok", "price_per_hour_micro_usd"] {
            assert_eq!(entry.get(key), k.get(key), "catalog {}: {key} {entry}", d.name);
            assert_eq!(row.get(key), None, "routes {}: a row of routes names no price ({key}) {row}", d.name);
        }
    }
    assert_eq!(by_route(&routes, "qwen")["wake_on_submit"], true);
    assert_eq!(by_route(&routes, "llama")["wake_on_submit"], false);
    for name in ["bare", "claude", "gemma"] {
        assert_eq!(by_route(&routes, name).get("wake_on_submit"), None, "{name} declares no wake key");
        assert_eq!(by_route(&listed, name).get("wake_on_submit"), None, "{name} declares no wake key");
    }
    assert_eq!(by_route(&listed, "claude").get("price_per_hour_micro_usd"), None, "a hosted route has no pod price");

    // the gateways by name with the address the file declares, in order of name, the one no route names too
    assert_eq!(
        catalog["gateways"],
        json!([{"name": "default", "base_url": s.default_url}, {"name": "pods", "base_url": s.pods_url}, {"name": "spare", "base_url": SPARE_URL}]),
        "{catalog}"
    );
    let s_doc = &openapi::doc()["components"]["schemas"]["sdc.daemon.CatalogGateway"];
    let mut props: Vec<&String> = s_doc["properties"].as_object().expect("the document has CatalogGateway").keys().collect();
    props.sort();
    assert_eq!(props, ["base_url", "name"], "a gateway of the catalog has its name and address only");
}

/// The OpenAPI document, generated from ESS, declares the new members with their types: `wake_on_submit` optional on a
/// row of `routes` and a route of the catalog, `price_per_hour_micro_usd` optional on a route of the catalog only, and
/// `gateways` required on the catalog's row.
#[test]
fn the_openapi_document_declares_wake_on_submit_the_pod_price_and_the_gateways() {
    let schemas = &openapi::doc()["components"]["schemas"];
    let required = |s: &Value| s["required"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect::<Vec<_>>();
    for schema in ["sdc.daemon.Routes.Row", "sdc.daemon.CatalogRoute"] {
        let s = &schemas[schema];
        assert_eq!(s["properties"]["wake_on_submit"]["type"], "boolean", "{schema}: {}", s["properties"]);
        assert!(!required(s).contains(&"wake_on_submit".to_owned()), "{schema} requires wake_on_submit");
    }
    assert_eq!(schemas["sdc.daemon.CatalogRoute"]["properties"]["price_per_hour_micro_usd"]["type"], "integer");
    assert!(!required(&schemas["sdc.daemon.CatalogRoute"]).contains(&"price_per_hour_micro_usd".to_owned()));
    assert!(schemas["sdc.daemon.Routes.Row"]["properties"].get("price_per_hour_micro_usd").is_none(), "a row of routes names no price");
    let row = &schemas["sdc.daemon.Catalog.Row"];
    assert_eq!(row["properties"]["gateways"]["type"], "array", "{}", row["properties"]);
    assert!(required(row).contains(&"gateways".to_owned()), "the catalog's row does not require gateways");
    let g = &schemas["sdc.daemon.CatalogGateway"];
    assert_eq!((g["properties"]["name"]["type"].clone(), g["properties"]["base_url"]["type"].clone()), (json!("string"), json!("string")), "{g}");
}

/// Each optional key of a managed route set alone (with the price `daily_cap_micro_usd` needs): the member that answers
/// it is present whatever else the route declares, in `routes` and the catalog, or the catalog alone for a price.
#[test]
fn each_optional_route_key_set_alone_is_answered_without_the_others() {
    // (key as the file writes it, value, member, on the row of routes too)
    let keys: [(&str, Value, &str, bool); 9] = [
        ("start_wait_seconds", json!(41), "start_wait_seconds", true),
        ("price_in_micro_usd_per_mtok", json!(42), "price_in_micro_usd_per_mtok", false),
        ("price_out_micro_usd_per_mtok", json!(43), "price_out_micro_usd_per_mtok", false),
        ("daily_cap_micro_usd", json!(44), "daily_cap_micro_usd", true),
        ("daily_max_llm_calls", json!(45), "daily_max_llm_calls", true),
        ("wake_on_submit", json!(false), "wake_on_submit", true),
        ("wake_daily_cap_micro_usd", json!(47), "wake_cap_micro_usd", true),
        ("wake_cost_micro_usd", json!(48), "wake_cost_micro_usd", true),
        ("price_per_hour_micro_usd", json!(49), "price_per_hour_micro_usd", false),
    ];
    // every optional key of the parser is in the list: a key added there without a case here is red
    let optional: Vec<&str> = runbook::routes::ROUTE_MEMBERS.iter().copied().filter(|k| !["gateway", "model", "kind"].contains(k)).collect();
    assert_eq!(keys.iter().map(|k| k.0).collect::<Vec<_>>(), optional, "the optional keys of ROUTE_MEMBERS");
    let pods = gateway_pods();
    let mut file = format!("[gateways.pods]\nbase_url = \"{}\"\n\n", pods.base_url);
    for (n, (key, value, _, _)) in keys.iter().enumerate() {
        file.push_str(&format!("[routes.k{n}]\ngateway = \"pods\"\nmodel = \"qwen-alias\"\nkind = \"managed\"\n{key} = {}\n", toml_value(value)));
        if *key == "daily_cap_micro_usd" {
            file.push_str("price_out_micro_usd_per_mtok = 1\n");
        }
        file.push('\n');
    }
    let l = live("route-keys-alone", &[], Some(&file));
    let routes = rows(&l, "/daemon/views/routes");
    let listed = catalog_row(&l)["routes"].as_array().unwrap().clone();
    for (n, (key, value, member, on_row)) in keys.iter().enumerate() {
        let name = format!("k{n}");
        let (row, entry) = (by_route(&routes, &name), by_route(&listed, &name));
        assert_eq!(entry.get(*member), Some(value), "catalog {name}: {key} alone is not answered as {member}: {entry}");
        let want = if *on_row { Some(value) } else { None };
        assert_eq!(row.get(*member), want, "routes {name}: {key} alone, {member}: {row}");
    }
}

/// The values of the query of a view: each parameter the document names, with a value that names nothing.
fn query_of(view: &str) -> String {
    let path = format!("/daemon/views/{view}");
    let params = openapi::doc()["paths"][&path]["get"]["parameters"].as_array().cloned().unwrap_or_default();
    let pairs: Vec<String> = params
        .iter()
        .filter_map(|p| p["name"].as_str())
        .map(|name| {
            let value = match name {
                "after_position" => "0",
                "state" | "run_state" => "Running",
                _ => "none-such",
            };
            format!("{name}={value}")
        })
        .collect();
    if pairs.is_empty() {
        path
    } else {
        format!("{path}?{}", pairs.join("&"))
    }
}

/// What no answer may hold: each gateway's token, each token file's path and its name, and the word `token_file`.
fn secrets(s: &Setup) -> Vec<String> {
    let mut out: Vec<String> = GATEWAYS.iter().map(|(_, t)| (*t).to_owned()).collect();
    for f in &s.tokens {
        out.push(f.display().to_string());
        out.push(f.file_name().unwrap().to_str().unwrap().to_owned());
    }
    out.push("token_file".to_owned());
    out
}

fn holds_none(face: &str, text: &str, secrets: &[String]) {
    for v in secrets {
        assert!(!text.contains(v.as_str()), "{face} holds {v}: {text}");
    }
}

fn catalog_cli(l: &Live) -> Value {
    let o = Command::new(BIN)
        .args(["catalog", "--json", "--daemon", &format!("http://{}", l.addr)])
        .env("RUNBOOK_NO_CONFIG", "1")
        .env_remove("RUNBOOK_DAEMON")
        .env_remove("RUNBOOK_TOKEN_FILE")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    serde_json::from_slice(&o.stdout).unwrap()
}

#[test]
fn no_view_tool_or_command_answers_a_gateway_token_a_token_file_or_its_path() {
    let s = setup("route-keys-tokens");
    let secrets = secrets(&s);
    for view in runbook::api::routes::VIEWS {
        let path = query_of(view);
        let r = send(s.l.addr, "GET", &path, &[], None);
        holds_none(&format!("GET {path} ({})", r.status), &r.text(), &secrets);
    }
    // the catalog was read with every gateway's address in it: the guard above saw a real answer
    assert!(rows(&s.l, "/daemon/views/catalog")[0]["gateways"].as_array().is_some_and(|g| g.len() == 3));
    let mcp = runbook::mcp::remote::Remote::parse(&format!("http://{}", s.l.addr), None).unwrap();
    for tool in ["describe_catalog", "list_routes"] {
        let answer = runbook::mcp::tools::call(&mcp, tool, &json!({})).unwrap();
        assert_eq!(answer.status, 200, "{tool}");
        holds_none(tool, &answer.body.to_string(), &secrets);
    }
    holds_none("runbook catalog --json", &catalog_cli(&s.l).to_string(), &secrets);
}

#[test]
fn the_gateways_of_the_catalog_reach_the_command_line_and_the_mcp_tool_unchanged() {
    let s = setup("route-keys-faces");
    let view = catalog_row(&s.l)["gateways"].clone();
    let mcp = runbook::mcp::remote::Remote::parse(&format!("http://{}", s.l.addr), None).unwrap();
    let tool = runbook::mcp::tools::call(&mcp, "describe_catalog", &json!({})).unwrap();
    let cli = catalog_cli(&s.l);
    let want = json!([{"name": "default", "base_url": s.default_url}, {"name": "pods", "base_url": s.pods_url}, {"name": "spare", "base_url": SPARE_URL}]);
    for (face, gateways) in [("view", &view), ("describe_catalog", &tool.body["rows"][0]["gateways"]), ("runbook catalog --json", &cli["rows"][0]["gateways"])] {
        assert_eq!(gateways, &want, "{face}");
        for g in gateways.as_array().unwrap() {
            assert_eq!(g.as_object().unwrap().keys().collect::<Vec<_>>(), ["name", "base_url"], "{face}: {g}");
        }
        holds_none(face, &gateways.to_string(), &secrets(&s));
    }
}

#[test]
fn a_base_url_with_user_information_a_query_or_a_fragment_still_stops_the_daemon_at_start() {
    let dir = super::state::scratch("route-keys-refused-files");
    let tokens = token_files(&dir);
    let route = "[routes.r1]\ngateway = \"pods\"\nmodel = \"m\"\nkind = \"hosted\"\n";
    let urls = ["http://rk-user:rk-pass-71c2@127.0.0.1:8097", "http://127.0.0.1:8097/v1?rk-key=rk-q-5e1a", "http://127.0.0.1:8097/v1#rk-frag-3b9d"];
    for (n, url) in urls.iter().enumerate() {
        for (table, key) in [("gateways.pods", "gateways.pods.base_url"), ("gateway", "gateway.base_url")] {
            let file = if table == "gateway" {
                format!("[gateway]\nbase_url = \"{url}\"\ntoken_file = \"{}\"\n{}", tokens[0].display(), route.replace("\"pods\"", "\"default\""))
            } else {
                format!("[gateways.pods]\nbase_url = \"{url}\"\ntoken_file = \"{}\"\n{route}", tokens[1].display())
            };
            let tag = format!("route-keys-refused-{n}-{}", table.replace('.', "-"));
            let d = super::state::scratch(&tag);
            std::fs::write(d.join("runbook.toml"), &file).unwrap();
            let mut cmd = Command::new(BIN);
            cmd.arg("serve").args(["--principal", super::PRINCIPAL, "--listen", "127.0.0.1:0"]).arg("--state-dir").arg(d.join("state"));
            cmd.env_remove("RUNBOOK_TOKEN").env("RUNBOOK_CONFIG", d.join("runbook.toml")).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
            let (status, out, err) = exits_within(cmd, Duration::from_secs(10));
            assert_eq!(status, Some(2), "{url} in {table}: the daemon started: {out} {err}");
            assert!(err.contains(key), "{url} in {table}: the refusal does not name {key}: {err}");
            for v in ["rk-user", "rk-pass", "rk-key", "rk-q-", "rk-frag", "8097"] {
                assert!(!err.contains(v) && !out.contains(v), "{url} in {table}: {v} is in the refusal: {err}");
            }
        }
    }
}

/// The rows of the table of `docs/daemon-api.md` under the heading `heading`: the first cell (a key in backticks) and the
/// second (the member that answers it).
fn key_table(page: &str, heading: &str) -> HashMap<String, String> {
    let start = page.lines().position(|l| l.trim_start_matches('#').trim() == heading).unwrap_or_else(|| panic!("docs/daemon-api.md has no heading {heading:?}"));
    let mut rows = HashMap::new();
    for line in page.lines().skip(start + 1).take_while(|l| !l.starts_with('#')) {
        let cells: Vec<&str> = line.split('|').map(str::trim).collect();
        if cells.len() < 4 || !cells[1].starts_with('`') {
            continue;
        }
        rows.insert(cells[1].trim_matches('`').to_owned(), cells[2].to_owned());
    }
    rows
}

#[test]
fn the_daemon_api_names_the_member_that_answers_every_key_a_route_or_a_gateway_takes() {
    let page = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/daemon-api.md")).unwrap();
    let table = key_table(&page, "Where a client reads each key of the file");
    let keys = runbook::routes::ROUTE_MEMBERS.iter().chain(runbook::routes::GATEWAY_MEMBERS.iter());
    for key in keys {
        let member = table.get(*key).unwrap_or_else(|| panic!("docs/daemon-api.md: the key {key} has no row in the table"));
        assert!(!member.is_empty(), "docs/daemon-api.md: the row of {key} names no member");
    }
    assert!(table.get("token_file").is_some_and(|m| m.contains("never")), "token_file is never answered: {table:?}");
}
