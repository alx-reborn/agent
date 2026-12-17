//! Model catalogs at startup: the bundled list with the `models-store.json` offline cache, then
//! the pi.dev overlay from a local catalog server (upstream `test/model-catalog-refresh.test.ts`).

use std::collections::BTreeMap;
use std::sync::Arc;

use pi_ai::auth::{ApiKeyCredential, Credential, InMemoryCredentialStore};
use pi_coding_agent::agent_session::{CatalogSetup, ModelRuntime, ModelRuntimeOptions};
use pi_coding_agent::catalog::{CatalogConfig, FileModelsStore};
use serde_json::json;

use crate::agent_session::http_mock::{Reply, Server};

async fn start(dir: &std::path::Path, catalog_url: &str) -> Arc<ModelRuntime> {
    let anthropic = Credential::ApiKey(ApiKeyCredential { key: Some("sk-test".into()), env: None });
    let credentials = BTreeMap::from([("anthropic".to_string(), anthropic)]);
    let options = ModelRuntimeOptions {
        models_path: dir.join("models.json"),
        credentials: Arc::new(InMemoryCredentialStore::new(credentials)),
        oauth: None,
        credential_env: crate::offline_guard::credential_free_env(),
    };
    let runtime = ModelRuntime::create(options).await;
    let setup = CatalogSetup {
        store: Arc::new(FileModelsStore::new(dir.join("models-store.json"))),
        config: CatalogConfig { catalog_base_url: Some(catalog_url.into()), ..CatalogConfig::default() },
    };
    runtime.enable_dynamic_catalogs(setup).await;
    Arc::new(runtime)
}

#[tokio::test]
async fn models_json_still_applies_over_dynamic_catalogs() {
    let dir = tempfile::tempdir().unwrap();
    let models = json!({"providers": {"local": {"baseUrl": "http://localhost:1", "api": "openai-completions",
        "apiKey": "key", "models": [{"id": "mine"}]}}});
    std::fs::write(dir.path().join("models.json"), models.to_string()).unwrap();
    let server = Server::start(|_| Reply::status(404)).await;
    let runtime = start(dir.path(), &server.url).await;
    assert!(runtime.get_model("local", "mine").is_some());
    assert!(runtime.has_configured_auth("local"));
    assert!(runtime.all_providers().contains(&("local".into(), "local".into())));
    assert!(runtime.all_models().len() > 100, "the bundled catalog stays");
}
