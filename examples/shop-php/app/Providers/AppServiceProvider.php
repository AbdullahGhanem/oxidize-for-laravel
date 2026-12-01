<?php

namespace App\Providers;

use App\Messages\SendOrderConfirmation;
use App\Messages\SendQuote;
use Illuminate\Support\ServiceProvider;
use Oxidize\Facades\Oxidize;

class AppServiceProvider extends ServiceProvider
{
    /**
     * Register any application services.
     */
    public function register(): void
    {
        //
    }

    /**
     * Bootstrap any application services.
     */
    public function boot(): void
    {
        Oxidize::handle('orders.confirmation', SendOrderConfirmation::class);
        Oxidize::handle('catalog.quote', SendQuote::class);
    }
}
