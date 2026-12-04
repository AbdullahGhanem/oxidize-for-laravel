<?php

namespace Oxidize\Events;

use Illuminate\Foundation\Events\Dispatchable;

/**
 * A shadow request got its answer from the Rust app. Listen for it to send the result to your
 * metrics, for example.
 */
class ShadowCompared
{
    use Dispatchable;

    /**
     * @param  string  $route  The route's URI pattern, such as "products/{product}".
     * @param  string  $path  The request's path.
     * @param  array<string, array{php: mixed, rust: mixed}>  $differences  Empty when the responses match.
     */
    public function __construct(
        public string $route,
        public string $path,
        public array $differences,
        public float $phpSeconds,
        public float $rustSeconds,
    ) {}

    public function matched(): bool
    {
        return $this->differences === [];
    }
}
