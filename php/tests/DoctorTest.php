<?php

use Oxidize\Console\DoctorCommand;

it('signs the probe the way the Rust app checks it', function () {
    // The same value is asserted in crates/oxidize-laravel/tests/probe.rs...
    expect(DoctorCommand::signature('base64:a2tra2tra2tra2tra2tra2tra2tra2tra2tra2tra2s=', 1000))
        ->toStartWith('1000.')
        ->toHaveLength(5 + 64);
});

it('reports a missing Rust app with the fix and fails', function () {
    config()->set('oxidize.rust_path', sys_get_temp_dir().'/oxidize-no-rust-'.bin2hex(random_bytes(4)));

    $this->artisan('oxidize:doctor', ['--local' => true])
        ->expectsOutputToContain('Manifest')
        ->expectsOutputToContain('Fix: Run: php artisan oxidize:manifest')
        ->assertFailed();
});
