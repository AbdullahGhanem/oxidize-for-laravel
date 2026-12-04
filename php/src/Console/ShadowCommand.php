<?php

namespace Oxidize\Console;

use Illuminate\Console\Command;
use Oxidize\Shadow;

class ShadowCommand extends Command
{
    protected $signature = 'oxidize:shadow
        {--reset : Forget the results}
        {--json : Print the results as JSON}';

    protected $description = 'Show how Rust answered the requests copied by the oxidize.shadow middleware';

    public function handle(Shadow $shadow): int
    {
        if ($this->option('reset')) {
            $shadow->reset();
            $this->components->info('The shadow results were reset.');

            return self::SUCCESS;
        }

        $stats = $shadow->stats();

        if ($this->option('json')) {
            $this->line(json_encode($stats, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR));

            return self::SUCCESS;
        }

        if ($stats === []) {
            $this->components->info('No shadow requests yet. Add the oxidize.shadow middleware to a PHP route that Rust also serves, then send it some traffic.');

            return self::SUCCESS;
        }

        $rows = [];
        foreach ($stats as $route => $result) {
            $rows[] = [
                '/'.ltrim($route, '/'),
                $result['compared'],
                $result['matched'],
                $result['mismatched'],
                $result['errors'],
                $result['php_ms'] !== null ? number_format($result['php_ms'], 1).' ms' : '',
                $result['rust_ms'] !== null ? number_format($result['rust_ms'], 1).' ms' : '',
                $result['last'] ? implode(', ', array_slice($result['last']['paths'], 0, 3)) : ($result['last_error']['error'] ?? ''),
            ];
        }

        $this->table(['Route', 'Compared', 'Matched', 'Different', 'Errors', 'PHP', 'Rust', 'Last difference'], $rows);
        $this->line('  <fg=gray>Times are measured inside PHP: PHP\'s handling of the request, and the round trip to Rust.</>');

        return collect($stats)->contains(fn ($result) => $result['mismatched'] > 0 || $result['errors'] > 0)
            ? self::FAILURE
            : self::SUCCESS;
    }
}
