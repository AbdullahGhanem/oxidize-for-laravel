<?php

namespace Oxidize\Http;

use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\DB;
use Oxidize\Manifest;
use Throwable;

class HandshakeController
{
    public function __invoke(Request $request): JsonResponse
    {
        $secret = config('oxidize.handshake_secret');
        abort_unless(
            app()->environment('local', 'testing')
            && in_array($request->server('REMOTE_ADDR'), ['127.0.0.1', '::1'], true)
            && ! $request->headers->has('Forwarded')
            && ! $request->headers->has('X-Forwarded-For')
            && is_string($secret)
            && strlen($secret) >= 32,
            404
        );

        $challenge = $request->header('X-Oxidize-Challenge', '');
        $signature = $request->header('X-Oxidize-Signature', '');
        abort_unless(
            preg_match('/\A([0-9]{1,12})\.[a-f0-9]{64}\z/', $challenge, $parts)
            && abs(time() - (int) $parts[1]) <= 60
            && hash_equals(hash_hmac('sha256', "oxidize-handshake-v1\n".$challenge, $secret), $signature),
            403
        );

        // Use the current Laravel encrypter, as EncryptCookies does (Illuminate/Cookie/Middleware/EncryptCookies.php).
        $response = [
            'challenge' => app('encrypter')->encryptString($challenge),
            'session_driver' => config('session.driver'),
            'session_cookie' => config('session.cookie'),
            'session_table' => config('session.table'),
            'session_files' => config('session.driver') === 'file' ? (realpath(config('session.files')) ?: null) : null,
            'redis_prefix' => (string) config('database.redis.options.prefix', ''),
            // SessionManager::createRedisDriver overrides the store's prefix when configured.
            'cache_prefix' => (string) (config('session.prefix') ?: config(
                'cache.stores.'.(config('session.store') ?? 'redis').'.prefix', config('cache.prefix', ''),
            )),
            'rust_queue' => config('oxidize.rust_queue'),
            'php_queues' => collect(config('queue.connections', []))
                ->filter(fn (array $queue) => in_array($queue['driver'] ?? null, ['database', 'redis'], true))
                ->map(fn (array $queue) => array_intersect_key($queue, array_flip(['driver', 'table', 'queue'])))
                ->values(),
            'migrations' => $this->migrations(),
            'manifest_hash' => app(Manifest::class)->build()['hash'],
        ];

        return response()->json($response)->header('Cache-Control', 'no-store');
    }

    private function migrations(): ?array
    {
        $setting = config('database.migrations', 'migrations');
        $table = is_array($setting) ? $setting['table'] : $setting;

        try {
            $db = DB::connection();
            if ($db->getTablePrefix().$table !== 'migrations') {
                return [];
            }

            return match ($db->getDriverName()) {
                'sqlite' => ($path = $db->selectOne("select file from pragma_database_list where name = 'main'")?->file)
                    ? ['sqlite', realpath($path) ?: $path]
                    : null,
                'mysql', 'mariadb' => ['mysql', ...array_values((array) $db->selectOne(
                    'select @@hostname as host, cast(@@port as char) as port, database() as db, cast(@@server_id as char) as server_id',
                ))],
                'pgsql' => ['pgsql', ...array_values((array) $db->selectOne(
                    "select current_database() as db, current_setting('port') as port,
                        extract(epoch from pg_postmaster_start_time())::text as started,
                        coalesce((select n.nspname from pg_class c join pg_namespace n on n.oid = c.relnamespace
                            where c.oid = to_regclass('migrations')), current_schema()) as schema",
                ))],
                default => null,
            };
        } catch (Throwable) {
            return null;
        }
    }
}
