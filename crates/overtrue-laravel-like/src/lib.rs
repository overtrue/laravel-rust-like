//! Laravel for Rust integration for the persistent SQLite like store.
use laravel::config::{Config, Env, Section};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;
pub use overtrue_like::*;

#[derive(Clone, Section)]
pub struct LikeConfig {
    /// Absolute path or filename relative to the host application's storage directory.
    #[env("LIKE_DATABASE", default = "like.sqlite")]
    pub database: String,
}

pub struct OvertrueLikeServiceProvider;

impl ServiceProvider for OvertrueLikeServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(async |app| {
            let config = app.config();
            let database = &config.section::<LikeConfig>().database;
            if database.trim().is_empty() {
                return Err(Error::InvalidPath.into());
            }
            let path = config.app.storage_path(database);
            Ok(LikeStore::open(path).await?)
        });
    }
}
