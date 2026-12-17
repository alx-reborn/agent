//! The built-in catalog set and `pi update --models` (upstream `refreshModelCatalogs` in
//! `package-manager-cli.ts` and the provider wiring in `core/model-runtime.ts`).

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use pi_ai::Model;
use pi_ai::auth::{AuthResolver, FileCredentialStore};
use tokio_util::sync::CancellationToken;

use super::refresh::{CatalogRefresher, DynamicCatalog, RefreshOptions, RefreshResult, ResolverCredentials};
use super::store::{FileModelsStore, models_store_path};
use crate::llama::LlamaProvider;

/// Time limit of startup refreshes and `pi update --models`.
pub const MODEL_REFRESH_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone, Debug, Default)]
pub struct CatalogConfig {
    /// pi-rust.com by default.
    pub catalog_base_url: Option<String>,
    /// Generation time of the bundled catalog; an older remote overlay is ignored.
    pub local_generated_at: Option<i64>,
    /// `models.json` text, for its Radius providers and provider base URLs.
    pub models_json: Option<String>,
    /// HTTP client of the catalog overlays; the shared client by default.
    pub client: Option<reqwest::Client>,
    /// HTTP client of account model lists, which must not follow redirects; by default
    /// `pi_ai::model_lists::list_client`.
    pub list_client: Option<reqwest::Client>,
}

/// ALX: only the llama.cpp router (a local server) has a dynamic catalog. The pi-rust.com overlay,
/// account model lists, and Radius gateway catalogs are off, so the bundled model list is the only
/// source and no catalog request goes to the network.
pub fn builtin_catalogs(_builtin: &[Model], _config: &CatalogConfig) -> Vec<Arc<dyn DynamicCatalog>> {
    vec![Arc::new(LlamaProvider::new())]
}

/// Run `refresher` with a time limit; the result is `aborted` when the limit or `cancel` ends it.
pub async fn refresh_with_timeout(
    refresher: &CatalogRefresher,
    catalogs: &[Arc<dyn DynamicCatalog>],
    allow_network: bool,
    force: bool,
    timeout: Duration,
    cancel: &CancellationToken,
) -> RefreshResult {
    let token = cancel.child_token();
    let timer = token.clone();
    let deadline = tokio::spawn(async move {
        tokio::time::sleep(timeout).await;
        timer.cancel();
    });
    let options = RefreshOptions { allow_network, providers: None, force, cancel: token };
    let result = refresher.refresh(catalogs, &options).await;
    deadline.abort();
    result
}

/// Turn a forced refresh result into the `pi update --models` outcome.
pub fn update_models_outcome(result: &RefreshResult) -> Result<String, String> {
    if result.aborted {
        return Err("Model catalog refresh timed out.".into());
    }
    if !result.errors.is_empty() {
        let details: Vec<String> =
            result.errors.iter().map(|(provider, error)| format!("{provider}: {error}")).collect();
        return Err(format!("Could not refresh model catalogs: {}", details.join("; ")));
    }
    Ok("Model catalogs refreshed".into())
}

/// `pi update --models`: force-refresh every configured catalog into `models-store.json`.
/// Runs even in offline mode, as the user asked for it.
pub async fn refresh_model_catalogs(agent_dir: &Path, config: &CatalogConfig) -> Result<String, String> {
    let models_json_path = crate::config::models_path(agent_dir);
    let (registry, _) = pi_ai::models::ModelRegistry::load_lenient(&models_json_path);
    let credential_store = Arc::new(FileCredentialStore::new(crate::config::auth_path(agent_dir)));
    let resolver = AuthResolver::new(credential_store, Arc::new(pi_ai::auth::oauth::builtin_oauth));
    resolver.set_provider_configs(registry.auth_configs());
    let refresher = CatalogRefresher::new(
        Arc::new(FileModelsStore::new(models_store_path(agent_dir))),
        Arc::new(ResolverCredentials::new(Arc::new(resolver))),
    );
    let mut config = config.clone();
    if config.models_json.is_none() {
        config.models_json = std::fs::read_to_string(&models_json_path).ok();
    }
    let catalogs = builtin_catalogs(pi_ai::models::builtin_models(), &config);
    let cancel = CancellationToken::new();
    let result = refresh_with_timeout(&refresher, &catalogs, true, true, MODEL_REFRESH_TIMEOUT, &cancel).await;
    update_models_outcome(&result)
}
