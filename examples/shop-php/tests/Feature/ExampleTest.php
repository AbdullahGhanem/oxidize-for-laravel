<?php

namespace Tests\Feature;

use App\Models\User;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Support\Facades\DB;
use Tests\TestCase;

class ExampleTest extends TestCase
{
    use RefreshDatabase;

    /**
     * A basic test example.
     */
    public function test_the_application_returns_a_successful_response(): void
    {
        $response = $this->get('/');

        $response->assertStatus(200);
    }

    public function test_trade_search_displays_the_php_cart_and_discount(): void
    {
        $buyer = User::factory()->create(['is_b2b' => true]);
        $category = DB::table('categories')->insertGetId(['name' => 'Fasteners']);
        $bolt = DB::table('products')->insertGetId([
            'category_id' => $category,
            'sku' => 'BOLT-TEST',
            'name' => 'Bolt Test',
            'net_cents' => 1137,
        ]);

        $this->getJson('/search/api?q=Bolt')->assertOk()
            ->assertJsonPath('products.0.net_cents', 1137);

        $this->actingAs($buyer)->post("/cart/$bolt")->assertRedirect('/cart');
        $this->getJson('/catalog/api?q=Bolt')->assertOk()
            ->assertJsonPath('cart_count', 1)
            ->assertJsonPath('is_b2b', true)
            ->assertJsonPath('products.0.net_cents', 966)
            ->assertJsonPath('products.0.category', 'Fasteners');
    }
}
