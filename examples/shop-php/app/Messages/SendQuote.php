<?php

namespace App\Messages;

use App\Models\Product;
use App\Models\User;
use Illuminate\Support\Facades\Mail;

class SendQuote
{
    public function handle(array $payload): void
    {
        $buyer = User::findOrFail($payload['user_id']);
        $product = Product::findOrFail($payload['product_id']);
        $net = number_format($product->netCentsFor($buyer) / 100, 2, '.', '');

        Mail::raw("Hello {$buyer->name},\n\nYour quote for {$product->name} ({$product->sku}): €{$net} net per unit.\n", function ($mail) use ($buyer, $product) {
            $mail->to($buyer->email)->subject("Quote for {$product->sku}");
        });
    }
}
