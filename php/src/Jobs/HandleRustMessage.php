<?php

namespace Oxidize\Jobs;

use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Queue\Queueable;
use Oxidize\Oxidize;

/**
 * A message from the Rust app, queued by oxidize_laravel::to_php() as an ordinary Laravel job so
 * `php artisan queue:work` and Horizon run it. It hands the message to the handler registered
 * with Oxidize::handle().
 *
 * The Rust side writes this job's serialized form itself, so changing its properties changes
 * the wire format: regenerate the fixtures and update crates/oxidize-laravel/src/queue/php.rs.
 */
class HandleRustMessage implements ShouldQueue
{
    use Queueable;

    /**
     * The attempts allowed, when the Rust dispatch sets them.
     *
     * @var int|null
     */
    public $tries;

    /**
     * The seconds to wait between attempts, when the Rust dispatch sets them.
     *
     * @var int|array<int, int>|null
     */
    public $backoff;

    /**
     * @param  array{v: int, id: string, name: string, payload: array<string, mixed>, attempts: int, created_at: int}  $message
     */
    public function __construct(public array $message) {}

    public function handle(Oxidize $oxidize): void
    {
        $oxidize->handleRustMessage($this->message, $this);
    }
}
