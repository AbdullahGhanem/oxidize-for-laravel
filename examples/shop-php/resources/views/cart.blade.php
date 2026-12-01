@extends('shop')
@section('title', 'Cart')
@section('content')
<h1>Your cart</h1>
@if (empty($items))
    <p class="notice">Your cart is empty.</p>
@else
    <ul class="cart-list">
        @foreach ($items as $item)
            @if ($product = $products->get($item['product_id']))
                <li class="panel">
                    <span><strong>{{ $product->name }}</strong> · Qty {{ $item['qty'] }}</span>
                    <form method="post" action="/cart/{{ $product->id }}">@csrf @method('DELETE') <button class="secondary" aria-label="Remove {{ $product->name }} from cart">Remove</button></form>
                </li>
            @endif
        @endforeach
    </ul>
@endif
<p><a href="/search">Continue shopping</a></p>
@endsection
