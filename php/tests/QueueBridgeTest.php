<?php

use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Redis;
use Oxidize\Exceptions\UnknownRustMessage;
use Oxidize\Facades\Oxidize;
use Oxidize\Jobs\HandleRustMessage;

class RecordingHandler
{
    public static array $received = [];

    public function handle(array $payload, array $message): void
    {
        static::$received[] = [$payload, $message];
    }
}

function rustMessage(array $overrides = []): array
{
    return array_merge([
        'v' => 1,
        'id' => '0199f3c2-5b8d-7f3e-9a16-2d4b8e0c7f53',
        'name' => 'orders.confirmation',
        'payload' => ['order_id' => 1001],
        'attempts' => 0,
        'created_at' => 1796150828,
    ], $overrides);
}

beforeEach(function () {
    RecordingHandler::$received = [];
});

it('runs rust messages with the registered handler', function () {
    Oxidize::handle('orders.confirmation', RecordingHandler::class);
    $job = (new HandleRustMessage(rustMessage()))->withFakeQueueInteractions();

    $job->handle(app(\Oxidize\Oxidize::class));

    $job->assertNotFailed();
    expect(RecordingHandler::$received)->toBe([[['order_id' => 1001], rustMessage()]]);
});

it('fails messages without a handler with a clear message', function () {
    $job = (new HandleRustMessage(rustMessage(['name' => 'orders.unknown'])))->withFakeQueueInteractions();

    $job->handle(app(\Oxidize\Oxidize::class));

    $job->assertFailedWith(UnknownRustMessage::class);
    expect(RecordingHandler::$received)->toBe([]);
});

it('fails messages from another envelope version', function () {
    Oxidize::handle('orders.confirmation', RecordingHandler::class);
    $job = (new HandleRustMessage(rustMessage(['v' => 2])))->withFakeQueueInteractions();

    $job->handle(app(\Oxidize\Oxidize::class));

    $job->assertFailedWith(UnknownRustMessage::class);
});

it('stores messages for rust in oxidize_messages, never in a jobs table', function () {
    $this->travelTo(now()->setTimestamp(1796150828));

    $id = Oxidize::toRust('search.reindex', ['category' => 'mugs', 'url' => 'https://shop.test/a/b']);
    Oxidize::toRust('search.reindex', [], queue: 'slow', delay: 60);

    $rows = DB::table('oxidize_messages')->orderBy('id')->get();
    expect($rows)->toHaveCount(2)
        ->and(DB::table('jobs')->count())->toBe(0)
        ->and($rows[0]->queue)->toBe('default')
        ->and((int) $rows[0]->available_at)->toBe(1796150828)
        ->and($rows[1]->queue)->toBe('slow')
        ->and((int) $rows[1]->available_at)->toBe(1796150888);

    expect($rows[0]->payload)->toBe(json_encode([
        'v' => 1, 'id' => $id, 'name' => 'search.reindex',
        'payload' => ['category' => 'mugs', 'url' => 'https://shop.test/a/b'],
        'attempts' => 0, 'created_at' => 1796150828,
    ], JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE));

    // An empty payload is still an object for the Rust job to deserialize...
    expect(json_decode($rows[1]->payload)->payload)->toEqual(new stdClass);
});

it('stores messages for rust in a redis list', function () {
    try {
        Redis::connection()->ping();
    } catch (Throwable) {
        $this->markTestSkipped('Needs Redis.');
    }
    config(['oxidize.rust_queue.driver' => 'redis']);
    Redis::connection()->del('oxidize:messages:default', 'oxidize:messages:default:delayed');

    $id = Oxidize::toRust('search.reindex', ['category' => 'mugs']);
    Oxidize::toRust('search.reindex', ['category' => 'later'], delay: 60);

    $list = Redis::connection()->lrange('oxidize:messages:default', 0, -1);
    $delayed = Redis::connection()->zrange('oxidize:messages:default:delayed', 0, -1);
    Redis::connection()->del('oxidize:messages:default', 'oxidize:messages:default:delayed');

    expect($list)->toHaveCount(1)
        ->and(json_decode($list[0], true)['id'])->toBe($id)
        ->and($delayed)->toHaveCount(1)
        ->and(json_decode($delayed[0], true)['payload'])->toBe(['category' => 'later']);
});
