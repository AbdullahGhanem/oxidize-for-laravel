<?php

use GuzzleHttp\Psr7\Response as PsrResponse;
use Illuminate\Http\Client\ConnectionException;
use Illuminate\Http\Client\Request as ClientRequest;
use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\Event;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Route;
use Oxidize\Events\ShadowCompared;
use Oxidize\Shadow;
use Symfony\Component\HttpFoundation\Response;

const RUST = 'http://rust.test';

beforeEach(function () {
    config([
        'app.key' => 'base64:'.base64_encode(str_repeat('k', 32)),
        'cache.default' => 'array',
        'oxidize.shadow.url' => RUST,
    ]);

    Route::get('/products/{product}', fn (string $product) => response()->json([
        'id' => (int) $product,
        'name' => 'Crab mug',
        'price' => 12.5,
        'generated_at' => 'php',
        'tags' => ['mug'],
    ]))->middleware('oxidize.shadow');
    Route::post('/products', fn () => 'created')->middleware('oxidize.shadow');
    Route::get('/sampled', fn () => 'ok')->middleware('oxidize.shadow:0');
    Route::get('/old', fn () => redirect('/new'))->middleware('oxidize.shadow');
});

function rustProduct(array $overrides = []): array
{
    return array_merge(['id' => 7, 'name' => 'Crab mug', 'price' => 12.50, 'generated_at' => 'rust', 'tags' => ['mug']], $overrides);
}

it('copies GET requests to Rust and records a match', function () {
    config(['oxidize.shadow.ignore' => ['generated_at']]);
    Http::fake([RUST.'/*' => Http::response(rustProduct())]);
    Event::fake([ShadowCompared::class]);

    $this->withHeaders(['Authorization' => 'Bearer 1|token', 'Cookie' => 'laravel-session=abc'])
        ->get('/products/7?ref=home')
        ->assertOk();

    Http::assertSent(function (ClientRequest $request) {
        [$time] = explode('.', $request->header(Shadow::HEADER)[0]);

        return $request->url() === RUST.'/products/7?ref=home'
            && $request->header('Authorization') === ['Bearer 1|token']
            && $request->header('Cookie') === ['laravel-session=abc']
            && $request->header(Shadow::HEADER) === [app(Shadow::class)->signature('/products/7?ref=home', (int) $time)];
    });

    Event::assertDispatched(ShadowCompared::class, fn (ShadowCompared $event) => $event->matched() && $event->route === 'products/{product}');

    $stats = app(Shadow::class)->stats();
    expect($stats['products/{product}'])->toMatchArray(['compared' => 1, 'matched' => 1, 'mismatched' => 0, 'errors' => 0]);
});

it('records which JSON paths differ', function () {
    Http::fake([RUST.'/*' => Http::response(rustProduct(['price' => '12.50', 'tags' => [], 'stock' => 3]))]);

    $this->get('/products/7')->assertOk();

    $stats = app(Shadow::class)->stats()['products/{product}'];
    expect($stats['mismatched'])->toBe(1)
        ->and($stats['last']['paths'])->toBe(['price', 'generated_at', 'tags.0', 'stock']);
});

it('compares statuses, redirects, content types and bodies', function () {
    $shadow = app(Shadow::class);
    $json = fn (int $status, string $body) => new PsrResponse($status, ['Content-Type' => 'application/json'], $body);

    expect($shadow->compare(new Response('{"a":1}', 200, ['Content-Type' => 'application/json']), $json(200, '{"a":1.0}')))->toBe([])
        ->and($shadow->compare(new Response('{"a":1}', 200, ['Content-Type' => 'application/json']), $json(404, '{"a":1}')))
        ->toBe(['status' => ['php' => 200, 'rust' => 404]])
        ->and($shadow->compare(new Response('[]', 200, ['Content-Type' => 'application/json']), $json(200, '{}')))->toBe([])
        ->and($shadow->compare(new Response('[1]', 200, ['Content-Type' => 'application/json']), $json(200, '{"a":1}')))
        ->toBe(['(root)' => ['php' => 'list of 1', 'rust' => 'object']])
        ->and($shadow->compare(new Response('<p>hi</p>', 200, ['Content-Type' => 'text/html']), new PsrResponse(200, ['Content-Type' => 'text/html'], '<p>hello</p>')))
        ->toBe(['body' => ['php' => '9 bytes', 'rust' => '12 bytes']])
        ->and($shadow->compare(new Response('{}', 200, ['Content-Type' => 'application/json']), new PsrResponse(200, ['Content-Type' => 'text/html'], '{}')))
        ->toHaveKey('content-type')
        ->and($shadow->compare(new Response('', 302, ['Location' => '/new']), new PsrResponse(302, ['Location' => '/elsewhere'])))
        ->toBe(['location' => ['php' => '/new', 'rust' => '/elsewhere']])
        ->and($shadow->compare(new Response('{"items":[{"at":1},{"at":2}]}', 200, ['Content-Type' => 'application/json']), $json(200, '{"items":[{"at":3},{"at":4}]}'), ['items.*.at']))
        ->toBe([]);
});

it('copies only GET and HEAD requests, and honors the sample', function () {
    Http::fake();

    $this->post('/products')->assertOk();
    $this->get('/sampled')->assertOk();

    Http::assertNothingSent();
    expect(app(Shadow::class)->stats())->toBe([]);
});

it('does not follow redirects and compares the location', function () {
    Http::fake([RUST.'/*' => Http::response('', 302, ['Location' => '/new'])]);

    $this->get('/old')->assertRedirect('/new');

    expect(app(Shadow::class)->stats()['old']['matched'])->toBe(1);
});

it('counts requests Rust did not answer', function () {
    Http::fake(fn () => throw new ConnectionException('Connection refused'));

    $this->get('/products/7')->assertOk();

    $stats = app(Shadow::class)->stats()['products/{product}'];
    expect($stats['errors'])->toBe(1)
        ->and($stats['compared'])->toBe(0)
        ->and($stats['last_error']['error'])->toBe('Connection refused');
});

it('reports the results and fails while routes differ', function () {
    Http::fake([RUST.'/*' => Http::response(rustProduct(['name' => 'Mug']))]);
    $this->get('/products/7');

    // One table row holds both, which older Laravel versions match only once with expectsOutputToContain()...
    expect(Artisan::call('oxidize:shadow'))->toBe(1)
        ->and(Artisan::output())->toContain('/products/{product}')->toContain('name');

    $this->artisan('oxidize:shadow --reset')->assertSuccessful();
    $this->artisan('oxidize:shadow')->expectsOutputToContain('No shadow requests yet')->assertSuccessful();
});
