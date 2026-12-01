<?php

use App\Models\User;
use Illuminate\Support\Facades\Auth;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Hash;
use Illuminate\Support\Facades\Route;

Route::get('/', function () {
    return view('welcome');
});

// Used by scripts/e2e.sh: logs a customer in with "remember me", fills their cart, and reports
// what the Rust app should read from the same session...
if (app()->environment('local', 'testing')) {
    Route::get('/e2e/login', function () {
        $user = User::firstWhere('email', 'e2e@example.com') ?? User::forceCreate([
            'name' => 'E2E Customer',
            'email' => 'e2e@example.com',
            'password' => Hash::make('password'),
        ]);

        Auth::login($user, remember: true);

        session()->put('cart', [
            'items' => [
                ['sku' => 'TSHIRT-RED-M', 'qty' => 2, 'price' => 19.99],
                ['sku' => 'MUG-CRAB', 'qty' => 1, 'price' => 12.5],
            ],
            'currency' => 'PLN',
        ]);
        session()->put('visits', 3);

        return [
            'session_id' => session()->getId(),
            'user_id' => $user->getAuthIdentifier(),
            'cart' => session('cart'),
            'driver' => config('session.driver'),
            'cookie' => config('session.cookie'),
            'csrf_token' => session()->token(),
        ];
    });

    // What PHP sees in the session now, after Rust may have written to it...
    Route::get('/e2e/session', function () {
        return [
            'user_id' => Auth::id(),
            'cart' => session('cart'),
            'status' => session('status'),
            'flash_new' => session('_flash.new'),
            'visits' => session('visits'),
            'intended' => session('url.intended'),
        ];
    });

    // What the queue bridge left behind, on both sides...
    Route::get('/e2e/queue-state', function () {
        return [
            'confirmations' => DB::table('order_confirmations')->orderBy('id')->get(['order_id', 'attempt']),
            'failed' => DB::table('failed_jobs')->orderBy('id')->pluck('exception')->map(fn ($exception) => strtok($exception, "\n")),
            'reindexes' => DB::table('search_reindexes')->orderBy('id')->get(['category', 'attempt']),
            'rust_failed' => DB::table('oxidize_failed_jobs')->orderBy('id')->pluck('error'),
            'messages_left' => DB::table('oxidize_messages')->count(),
        ];
    });

    Route::get('/e2e/logout', function () {
        Auth::logout();
        session()->invalidate();
        session()->regenerateToken();

        return ['logged_out' => true];
    });

    // Changes the password behind the session's back, as another device would...
    Route::get('/e2e/password', function () {
        User::where('email', 'e2e@example.com')->firstOrFail()
            ->forceFill(['password' => Hash::make('a-new-password')])
            ->save();

        return ['password_changed' => true];
    });
}
