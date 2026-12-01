<?php

namespace Oxidize\Tests;

use Orchestra\Testbench\TestCase as Orchestra;
use Oxidize\OxidizeServiceProvider;

abstract class TestCase extends Orchestra
{
    protected function getPackageProviders($app): array
    {
        return [OxidizeServiceProvider::class];
    }

    protected function defineDatabaseMigrations(): void
    {
        $this->loadLaravelMigrations();
        $this->loadMigrationsFrom(__DIR__.'/../database/migrations');
    }
}
