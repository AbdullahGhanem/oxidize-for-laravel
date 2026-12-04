<?php

namespace Oxidize\Http\Middleware;

use Closure;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Log;
use Oxidize\Events\ShadowCompared;
use Oxidize\Shadow;
use Psr\Log\LoggerInterface;
use Symfony\Component\HttpFoundation\Response;
use Symfony\Component\HttpFoundation\StreamedResponse;
use Throwable;

/**
 * Answers from PHP, then sends a copy of the GET request to the Rust app and compares the two
 * responses. Register it on a route you are moving to Rust: `->middleware('oxidize.shadow')`,
 * or `oxidize.shadow:10` to copy 10% of the requests.
 *
 * The copy goes out in terminate(), after the response was sent to the client (with PHP-FPM
 * and FrankenPHP; `php artisan serve` waits for it). It carries the client's cookies and
 * Authorization header, so Rust sees the same user, and a signed X-Oxidize-Shadow header, so
 * Rust doesn't count it against shared rate limits or save session changes.
 */
class ShadowToRust
{
    public function __construct(protected Shadow $shadow) {}

    public function handle(Request $request, Closure $next, ?string $sample = null): Response
    {
        $started = microtime(true);
        $response = $next($request);

        if ($this->shouldCopy($request, $response, $sample)) {
            $request->attributes->set('oxidize.shadow', microtime(true) - $started);
        }

        return $response;
    }

    public function terminate(Request $request, Response $response): void
    {
        $phpSeconds = $request->attributes->get('oxidize.shadow');
        if ($phpSeconds === null) {
            return;
        }

        $route = $this->shadow->routeKey($request);
        $path = $request->getRequestUri();
        $started = microtime(true);

        try {
            $rust = Http::timeout((float) config('oxidize.shadow.timeout', 2))
                ->withoutRedirecting()
                ->withHeaders(array_filter([
                    'Accept' => $request->header('Accept'),
                    'Accept-Language' => $request->header('Accept-Language'),
                    'Authorization' => $request->header('Authorization'),
                    'Cookie' => $request->header('Cookie'),
                    'User-Agent' => $request->header('User-Agent'),
                    'X-Requested-With' => $request->header('X-Requested-With'),
                    'X-Forwarded-For' => $request->ip(),
                    Shadow::HEADER => $this->shadow->signature($path),
                ], fn ($value) => $value !== null && $value !== ''))
                ->send($request->getMethod(), rtrim((string) config('oxidize.shadow.url'), '/').$path);
        } catch (Throwable $e) {
            $this->shadow->recordError($route, $e->getMessage());
            $this->log()->warning('Oxidize shadow request failed', ['route' => $route, 'error' => $e->getMessage()]);

            return;
        }

        $differences = $this->shadow->compare($response, $rust->toPsrResponse(), (array) config('oxidize.shadow.ignore', []));
        $rustSeconds = microtime(true) - $started;

        $this->shadow->record($route, $differences, $phpSeconds, $rustSeconds);
        event(new ShadowCompared($route, $request->path(), $differences, $phpSeconds, $rustSeconds));

        if ($differences !== []) {
            $this->log()->warning('Oxidize shadow mismatch', [
                'route' => $route,
                'differences' => config('oxidize.shadow.log_values')
                    ? $differences
                    : array_keys($differences),
            ]);
        }
    }

    protected function shouldCopy(Request $request, Response $response, ?string $sample): bool
    {
        if (! config('oxidize.shadow.enabled', true) || ! in_array($request->getMethod(), ['GET', 'HEAD'], true)) {
            return false;
        }

        // A streamed or file response has no body to compare...
        if ($response instanceof StreamedResponse || $response->getContent() === false) {
            return false;
        }

        $percent = $sample !== null ? (int) $sample : (int) config('oxidize.shadow.sample', 100);

        return $percent >= 100 || ($percent > 0 && random_int(1, 100) <= $percent);
    }

    protected function log(): LoggerInterface
    {
        return Log::channel(config('oxidize.shadow.log_channel'));
    }
}
