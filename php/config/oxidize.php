<?php

return [

    /*
    |--------------------------------------------------------------------------
    | Rust app
    |--------------------------------------------------------------------------
    |
    | The Laravel for Rust app lives in rust_path (./rust by default), and
    | `php artisan oxidize:manifest` writes this app's resolved settings to
    | the manifest file it reads. The manifest never contains secrets.
    |
    */

    'rust_path' => env('OXIDIZE_RUST_PATH', base_path('rust')),

    'manifest' => env('OXIDIZE_MANIFEST'),

    // Enable the signed handshake on the local PHP listener.
    'handshake_secret' => env('OXIDIZE_HANDSHAKE_SECRET'),

    /*
    |--------------------------------------------------------------------------
    | Messages to Rust
    |--------------------------------------------------------------------------
    |
    | Oxidize::toRust() stores messages for the Rust app here, never in a jobs
    | table. "database" uses the table below on the given connection, "redis"
    | uses the list "oxidize:messages:{queue}" on the given Redis connection.
    | The Rust app reads them with its "oxidize" queue connection.
    |
    */

    'rust_queue' => [
        'driver' => env('OXIDIZE_RUST_QUEUE_DRIVER', 'database'),
        'connection' => env('OXIDIZE_RUST_QUEUE_CONNECTION'),
        'table' => env('OXIDIZE_RUST_QUEUE_TABLE', 'oxidize_messages'),
        'queue' => env('OXIDIZE_RUST_QUEUE', 'default'),
    ],

];
