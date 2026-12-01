<?php

namespace Oxidize\Tests;

use Oxidize\OxidizeServiceProvider;

class ServiceProviderTest extends TestCase
{
    public function test_the_provider_is_registered(): void
    {
        $this->assertInstanceOf(OxidizeServiceProvider::class, $this->app->getProvider(OxidizeServiceProvider::class));
    }

    public function test_the_config_is_merged(): void
    {
        $this->assertIsArray(config('oxidize'));
    }
}
