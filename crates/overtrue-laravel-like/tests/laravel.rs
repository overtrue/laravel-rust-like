use laravel::container::Inject;
use laravel::foundation::Application;
use laravel::testing::MakesHttpRequests;
use overtrue_laravel_like::*;
use std::sync::Arc;

fn create() -> Application {
    let dir = Arc::new(tempfile::tempdir().unwrap());
    let database = dir.path().join("test.sqlite");
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("LIKE_DATABASE", database.to_str().unwrap())])
        .with_providers(|providers| {
            providers.add(OvertrueLikeServiceProvider);
        })
        .with_services(move |services| {
            services.instance(dir.clone());
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/count", async |store: Inject<LikeStore>| {
                    store
                        .total_likers(&Target::user(2))
                        .await
                        .unwrap()
                        .to_string()
                });
            });
        })
        .create()
}

#[laravel::test(app = create)]
async fn injects_a_persistent_store_in_the_host_route(app: Application) -> laravel::Result<()> {
    let config = app.config().section::<LikeConfig>();
    let dir = app.resolve::<Arc<tempfile::TempDir>>().await;
    assert_eq!(
        dir.path().join("test.sqlite").to_str().unwrap(),
        config.database
    );
    let store = app.resolve::<LikeStore>().await;
    app.get("/count").await.assert_ok().assert_see("0");
    let liked = store.like("1", &Target::user(2)).await?;
    let other = LikeStore::open(&config.database).await?;
    assert_eq!(liked, other.like("1", &Target::user(2)).await?);
    app.get("/count").await.assert_ok().assert_see("1");
    other.unlike("1", &Target::user(2)).await?;
    app.get("/count").await.assert_ok().assert_see("0");
    Ok(())
}

fn defaults() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(OvertrueLikeServiceProvider);
        })
        .create()
}

#[laravel::test(app = defaults)]
async fn defaults_to_a_dedicated_file(app: Application) {
    assert_eq!(app.config().section::<LikeConfig>().database, "like.sqlite");
}
