@extends('shop')
@section('title', 'Catalog')
@section('content')
<h1>Workshop catalog</h1>
<p class="intro">{{ $is_b2b ? 'Trade pricing includes a 15% discount. Prices exclude VAT.' : 'Search workshop supplies by name. Prices exclude VAT.' }}</p>
@if (request()->boolean('quoted'))
    <p class="notice" role="status">Your quote request has been accepted.</p>
@endif
<form class="filters" action="/search" method="get" role="search">
    <label class="control">Product name <input type="search" name="q" autocomplete="off" value="{{ $query }}" placeholder="Try Bolt or Drill bit…" maxlength="100"></label>
    <label class="control">Category <select name="category">
        <option value="">All categories</option>
        @foreach ($categories as $option)
            <option value="{{ $option->id }}" @selected($category === $option->id)>{{ $option->name }}</option>
        @endforeach
    </select></label>
    <button>Search catalog</button>
</form>
@if ($products->isEmpty())
    <p class="notice">No products match. Try a different name or category.</p>
@else
    <ul class="grid">
    @foreach ($products as $product)
        <li class="card">
            <p class="meta">{{ $product['category'] }} · {{ $product['sku'] }}</p>
            <h2>{{ $product['name'] }}</h2>
            <p class="price">€{{ $product['price'] }} <small>net</small>
                @if ($is_b2b)<s>€{{ number_format($product['list_net_cents'] / 100, 2, '.', '') }}</s>@endif
            </p>
            <div class="actions">
                <form method="post" action="/cart/{{ $product['id'] }}">@csrf <button class="secondary" aria-label="Add {{ $product['name'] }} to cart">Add to cart</button></form>
                @auth
                    <form method="post" action="/search/{{ $product['id'] }}/quote">@csrf <button aria-label="Ask for a quote for {{ $product['name'] }}">Ask for a quote</button></form>
                @else
                    <a href="/login">Sign in for quotes</a>
                @endauth
            </div>
        </li>
    @endforeach
    </ul>
@endif
@endsection
