<?php

namespace Oxidize\Console;

use Illuminate\Console\Command;
use Oxidize\Manifest;

class ManifestCommand extends Command
{
    protected $signature = 'oxidize:manifest
        {--path= : Write the manifest here instead of rust/oxidize.json}
        {--if-installed : Do nothing when the Rust app directory does not exist (for Composer hooks)}
        {--check : Exit with 1 when the written manifest is missing or stale, without writing}';

    protected $description = 'Write the resolved PHP configuration the Rust app reads (no secrets)';

    public function handle(Manifest $manifest): int
    {
        $path = $this->option('path') ?: $manifest->path();

        if ($this->option('if-installed') && ! $this->option('path') && ! is_dir(dirname($path))) {
            return self::SUCCESS;
        }

        if ($this->option('check')) {
            $fresh = $manifest->build()['hash'];
            if ($manifest->writtenHash($path) === $fresh) {
                $this->components->info("The manifest at {$this->relative($path)} is up to date.");

                return self::SUCCESS;
            }

            $this->components->error("The manifest at {$this->relative($path)} is missing or stale. Run: php artisan oxidize:manifest");

            return self::FAILURE;
        }

        $changed = $manifest->write($path);

        $this->components->info(($changed ? 'Wrote ' : 'Unchanged: ').$this->relative($path));

        return self::SUCCESS;
    }

    private function relative(string $path): string
    {
        $base = rtrim(base_path(), '/\\').DIRECTORY_SEPARATOR;

        return str_starts_with($path, $base) ? substr($path, strlen($base)) : $path;
    }
}
