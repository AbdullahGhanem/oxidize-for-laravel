<?php

namespace Oxidize\Facades;

use Illuminate\Support\Facades\Facade;

/**
 * @method static \Oxidize\Oxidize handle(string $name, string $handler)
 * @method static string|null handlerFor(string $name)
 * @method static string toRust(string $name, array $payload = [], ?string $queue = null, int $delay = 0)
 *
 * @see \Oxidize\Oxidize
 */
class Oxidize extends Facade
{
    protected static function getFacadeAccessor(): string
    {
        return \Oxidize\Oxidize::class;
    }
}
