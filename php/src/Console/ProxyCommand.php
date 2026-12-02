<?php

namespace Oxidize\Console;

use Illuminate\Console\Command;
use InvalidArgumentException;
use Oxidize\Manifest;
use Oxidize\ProxyConfig;
use Oxidize\Toolchain;
use Symfony\Component\Console\Formatter\OutputFormatter;
use Symfony\Component\Process\Process;

class ProxyCommand extends Command
{
    protected $signature = 'oxidize:proxy
        {server : nginx, caddy or traefik}
        {--php-upstream= : PHP: http://host:port, fastcgi://host:port or unix:/path/to/php-fpm.sock}
        {--rust-upstream=http://127.0.0.1:8000 : The Rust app}
        {--server-name= : The site name (default: the host of APP_URL)}
        {--root= : The PHP public directory for FastCGI (default: this app\'s public path)}
        {--routes= : Read the routes from a `laravel route:list --json` file instead of the Rust app}
        {--include-framework : Also send framework routes such as /broadcasting/auth to Rust}
        {--output= : Write the configuration to this file (shows a diff when it exists)}
        {--dry-run : With --output, show the diff without writing}';

    protected $description = 'Generate Nginx, Caddy or Traefik rules that send the Rust app\'s routes to Rust and the rest to PHP';

    public function handle(Manifest $manifest, Toolchain $toolchain): int
    {
        $server = (string) $this->argument('server');
        if (! in_array($server, ProxyConfig::SERVERS, true)) {
            $this->components->error("Unknown server [$server]. Use one of: ".implode(', ', ProxyConfig::SERVERS).'.');

            return self::FAILURE;
        }

        $routes = $this->routes($manifest, $toolchain);
        if ($routes === null) {
            return self::FAILURE;
        }

        $config = new ProxyConfig(
            $routes,
            rustUpstream: (string) $this->option('rust-upstream'),
            phpUpstream: (string) ($this->option('php-upstream') ?: ($server === 'traefik' ? 'http://127.0.0.1:8001' : 'fastcgi://127.0.0.1:9000')),
            serverName: (string) ($this->option('server-name') ?: (parse_url((string) config('app.url'), PHP_URL_HOST) ?: 'localhost')),
            root: (string) ($this->option('root') ?: public_path()),
            includeFramework: (bool) $this->option('include-framework'),
        );

        try {
            $rendered = $config->render($server);
        } catch (InvalidArgumentException $exception) {
            $this->components->error($exception->getMessage());

            return self::FAILURE;
        }

        $output = $this->option('output');
        if (! $output) {
            $this->output->write($rendered, false, \Symfony\Component\Console\Output\OutputInterface::OUTPUT_RAW);

            return self::SUCCESS;
        }

        $existing = is_file($output) ? file_get_contents($output) : null;
        if ($existing === $rendered) {
            $this->components->info("$output is up to date.");

            return self::SUCCESS;
        }
        if ($existing !== null) {
            $this->line(self::diff($existing, $rendered, $output));
        }
        if ($this->option('dry-run')) {
            return self::SUCCESS;
        }

        file_put_contents($output, $rendered);
        $this->components->info(($existing === null ? 'Wrote ' : 'Updated ').$output.'. Reload the server to apply it.');

        return self::SUCCESS;
    }

    /** @return list<array<string, mixed>>|null */
    private function routes(Manifest $manifest, Toolchain $toolchain): ?array
    {
        if ($file = $this->option('routes')) {
            $json = @file_get_contents($file);
        } else {
            $cli = $toolchain->laravelCli();
            if ($cli === null || ! is_dir($manifest->rustPath())) {
                $this->components->error('Reading the routes needs the Rust app and the Laravel CLI. Pass --routes=<file> with the output of `laravel route:list --json` instead.');

                return null;
            }

            $process = new Process([$cli, 'route:list', '--json'], $manifest->rustPath(), $toolchain->rustEnvironment(), null, null);
            $process->run();
            if (! $process->isSuccessful()) {
                $this->components->error('`laravel route:list --json` failed: '.trim($process->getErrorOutput()));

                return null;
            }
            $json = $process->getOutput();
        }

        // The CLI may print build messages before the JSON...
        $start = strpos((string) $json, '[');
        $routes = $start === false ? null : json_decode(substr($json, $start), true);
        if (! is_array($routes)) {
            $this->components->error('The route list is not valid JSON.');

            return null;
        }

        return $routes;
    }

    /** A unified-style line diff, enough to review a generated config. */
    private static function diff(string $old, string $new, string $name): string
    {
        $a = explode("\n", $old);
        $b = explode("\n", $new);
        $n = count($a);
        $m = count($b);
        $lcs = array_fill(0, $n + 1, array_fill(0, $m + 1, 0));
        for ($i = $n - 1; $i >= 0; $i--) {
            for ($j = $m - 1; $j >= 0; $j--) {
                $lcs[$i][$j] = $a[$i] === $b[$j] ? $lcs[$i + 1][$j + 1] + 1 : max($lcs[$i + 1][$j], $lcs[$i][$j + 1]);
            }
        }

        $lines = ["--- $name", "+++ $name (generated)"];
        for ($i = 0, $j = 0; $i < $n || $j < $m;) {
            if ($i < $n && $j < $m && $a[$i] === $b[$j]) {
                $i++;
                $j++;
            } elseif ($j < $m && ($i >= $n || $lcs[$i][$j + 1] >= $lcs[$i + 1][$j])) {
                $lines[] = '<fg=green>+'.OutputFormatter::escape($b[$j++]).'</>';
            } else {
                $lines[] = '<fg=red>-'.OutputFormatter::escape($a[$i++]).'</>';
            }
        }

        return implode("\n", $lines);
    }
}
