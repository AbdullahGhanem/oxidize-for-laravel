use laravel::db::{self, values};
use laravel::queue::{Attempt, Queueable, job};

/// Rebuilds a category's search index. The PHP app sends it as the `search.reindex` message
/// (`Oxidize::toRust('search.reindex', ['category' => 'mugs'])`).
#[derive(Queueable)]
pub struct ReindexProducts {
    pub category: String,
    /// Fails the first attempts, so the end-to-end test can exercise retries.
    #[serde(default)]
    pub fail_times: u32,
}

#[job(name = "search.reindex-products", tries = 3)]
impl ReindexProducts {
    async fn handle(self, attempt: &Attempt) -> laravel::Result<()> {
        if attempt.number() <= self.fail_times {
            return Err(laravel::Error::msg(format!(
                "the search index is down (attempt {})",
                attempt.number()
            )));
        }

        db::table("search_reindexes")
            .insert(values! { category: self.category, attempt: i64::from(attempt.number()) })
            .await?;

        Ok(())
    }
}
