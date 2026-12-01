<?php

namespace Oxidize;

use Illuminate\Support\ServiceProvider;
use Oxidize\Console\FixturesCommand;

class OxidizeServiceProvider extends ServiceProvider
{
    public function register(): void
    {
        $this->mergeConfigFrom(__DIR__.'/../config/oxidize.php', 'oxidize');
    }

    public function boot(): void
    {
        if ($this->app->runningInConsole()) {
            $this->publishes([
                __DIR__.'/../config/oxidize.php' => config_path('oxidize.php'),
            ], 'oxidize-config');

            $this->commands([FixturesCommand::class]);
        }
    }
}
