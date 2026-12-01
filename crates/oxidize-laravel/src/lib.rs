//! Bridge between a Laravel PHP application and a Laravel for Rust application
//! sharing the same domain, database, and Redis.

use laravel::foundation::ServiceProvider;

/// Registers Oxidize's services with a Laravel for Rust application.
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(oxidize_laravel::OxidizeServiceProvider);
/// })
/// ```
#[derive(Debug, Default, Clone, Copy)]
pub struct OxidizeServiceProvider;

impl ServiceProvider for OxidizeServiceProvider {}
