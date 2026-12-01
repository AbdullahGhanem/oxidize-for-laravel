<?php

namespace Oxidize\Console;

use Illuminate\Console\Command;

class InstallCommand extends Command
{
    protected $signature = 'oxidize:install';

    protected $description = 'Publish Oxidize configuration and show how to enable the local handshake';

    public function handle(): int
    {
        $status = $this->call('vendor:publish', ['--tag' => 'oxidize-config']);
        if ($status === self::SUCCESS) {
            $this->info('For the local diagnostic route, set OXIDIZE_HANDSHAKE_SECRET to the same random secret (at least 32 characters) in both apps.');
            $this->line('Set OXIDIZE_HANDSHAKE_URL in Rust to the PHP app’s direct loopback URL ending in /oxidize/handshake.');
        }

        return $status;
    }
}
