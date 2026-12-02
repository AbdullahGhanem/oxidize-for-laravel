<?php

namespace Oxidize\Tests;

use Illuminate\Support\Facades\File;
use Oxidize\Manifest;
use Oxidize\Oxidize;

class ManifestTest extends TestCase
{
    private string $dir;

    protected function setUp(): void
    {
        parent::setUp();

        $this->dir = sys_get_temp_dir().'/oxidize-manifest-'.bin2hex(random_bytes(4));
        config()->set('oxidize.rust_path', $this->dir);
    }

    protected function tearDown(): void
    {
        File::deleteDirectory($this->dir);

        parent::tearDown();
    }

    protected function defineEnvironment($app): void
    {
        $app['config']->set('app.key', 'base64:'.base64_encode(str_repeat('k', 32)));
        $app['config']->set('database.redis.default.password', 'redis-secret');
        $app['config']->set('database.redis.default.url', 'redis://user:redis-secret@redis.test:6379/3');
        $app['config']->set('database.connections.mysql.password', 'db-secret');
        $app['config']->set('session.cookie', 'shop_session');
        $app['config']->set('session.lifetime', 30);
    }

    public function test_it_writes_the_resolved_config_without_secrets(): void
    {
        $this->artisan('oxidize:manifest')->assertSuccessful();

        $json = file_get_contents($this->dir.'/oxidize.json');
        $manifest = json_decode($json, true);

        $this->assertSame(Manifest::FORMAT, $manifest['format']);
        $this->assertSame(Oxidize::PACKAGE_VERSION, $manifest['oxidize']);
        $this->assertSame('shop_session', $manifest['session']['cookie']);
        $this->assertSame(30, $manifest['session']['lifetime']);
        $this->assertSame('AES-256-CBC', $manifest['app']['cipher']);
        $this->assertSame('web', $manifest['auth']['guard']);
        $this->assertSame('redis://user@redis.test:6379/3', $manifest['redis']['connections']['default']['url']);
        $this->assertSame(Manifest::SECRETS, $manifest['secrets']);
        $this->assertSame(Manifest::hash($manifest), $manifest['hash']);

        foreach (['redis-secret', 'db-secret', config('app.key')] as $secret) {
            $this->assertStringNotContainsString($secret, $json);
        }
    }

    public function test_the_hash_changes_with_the_config_and_check_reports_it(): void
    {
        $this->artisan('oxidize:manifest')->assertSuccessful();
        $this->artisan('oxidize:manifest --check')->assertSuccessful();

        config()->set('session.lifetime', 45);

        $this->artisan('oxidize:manifest --check')->assertFailed();
        $this->artisan('oxidize:manifest')->assertSuccessful();
        $this->artisan('oxidize:manifest --check')->assertSuccessful();
    }

    public function test_the_composer_hook_does_nothing_before_the_rust_app_exists(): void
    {
        $this->artisan('oxidize:manifest --if-installed')->assertSuccessful();
        $this->assertDirectoryDoesNotExist($this->dir);

        File::ensureDirectoryExists($this->dir);
        $this->artisan('oxidize:manifest --if-installed')->assertSuccessful();
        $this->assertFileExists($this->dir.'/oxidize.json');
    }
}
