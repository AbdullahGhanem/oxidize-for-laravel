<?php

namespace Oxidize;

use Illuminate\Support\ServiceProvider;
use Illuminate\Support\Facades\Route;
use Oxidize\Console\DevCommand;
use Oxidize\Console\DoctorCommand;
use Oxidize\Console\FixturesCommand;
use Oxidize\Console\InstallCommand;
use Oxidize\Console\ManifestCommand;
use Oxidize\Console\ProxyCommand;
use Oxidize\Console\SchemaFixturesCommand;
use Oxidize\Http\HandshakeController;

class OxidizeServiceProvider extends ServiceProvider
{
    public function register(): void
    {
        $this->mergeConfigFrom(__DIR__.'/../config/oxidize.php', 'oxidize');

        $this->app->singleton(Oxidize::class);
        $this->app->singleton(Manifest::class);
    }

    public function boot(): void
    {
        $this->loadMigrationsFrom(__DIR__.'/../database/migrations');

        if (! $this->app->routesAreCached() && $this->app->environment('local', 'testing') && config('oxidize.handshake_secret')) {
            Route::get('/oxidize/handshake', HandshakeController::class);
        }

        if ($this->app->runningInConsole()) {
            $this->publishes([
                __DIR__.'/../config/oxidize.php' => config_path('oxidize.php'),
            ], 'oxidize-config');

            $this->commands([
                FixturesCommand::class,
                SchemaFixturesCommand::class,
                InstallCommand::class,
                ManifestCommand::class,
                DevCommand::class,
                ProxyCommand::class,
                DoctorCommand::class,
            ]);
        }
    }
}
