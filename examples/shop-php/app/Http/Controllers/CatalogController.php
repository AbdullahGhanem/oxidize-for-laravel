<?php

namespace App\Http\Controllers;

use App\Models\Category;
use App\Models\Product;
use Illuminate\Http\Request;

class CatalogController extends Controller
{
    public function index(Request $request)
    {
        $query = trim($request->string('q')->substr(0, 100)->toString());
        $category = $request->integer('category') ?: null;
        $buyer = $request->user();
        $products = Product::with('category')
            ->when($query !== '', fn ($builder) => $builder->whereRaw("name like ? escape '!'", [
                strtr($query, ['!' => '!!', '%' => '!%', '_' => '!_']).'%',
            ]))
            ->when($category !== null, fn ($builder) => $builder->where('category_id', $category))
            ->orderBy('name')->orderBy('id')->limit(24)->get()
            ->map(fn (Product $product) => [
                'id' => $product->id,
                'sku' => $product->sku,
                'name' => $product->name,
                'category' => $product->category->name,
                'net_cents' => $product->netCentsFor($buyer),
                'list_net_cents' => $product->net_cents,
                'list_price' => number_format($product->net_cents / 100, 2, '.', ''),
                'price' => number_format($product->netCentsFor($buyer) / 100, 2, '.', ''),
            ]);

        $cartCount = array_sum(array_column($request->session()->get('cart.items', []), 'qty'));
        $data = ['products' => $products, 'cart_count' => $cartCount, 'is_b2b' => (bool) $buyer?->is_b2b];

        if ($request->routeIs('catalog.api.*')) {
            return response()->json($data)->header('Cache-Control', 'private, no-store');
        }

        return response()->view('catalog', $data + [
            'query' => $query,
            'category' => $category,
            'categories' => Category::orderBy('name')->get(),
        ])->header('Cache-Control', 'private, no-store');
    }
}
