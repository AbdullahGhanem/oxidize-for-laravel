use laravel::Application;
use oxidize_laravel::OxidizeServiceProvider;

fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(OxidizeServiceProvider);
        })
        .create()
}

#[laravel::test]
async fn the_application_boots_with_the_provider() {
    create().boot().await.expect("the application should boot");
}
