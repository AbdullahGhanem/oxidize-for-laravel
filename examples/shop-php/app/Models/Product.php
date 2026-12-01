<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;

class Product extends Model
{
    public $timestamps = false;

    public function category(): BelongsTo
    {
        return $this->belongsTo(Category::class);
    }

    public function netCentsFor(?User $buyer): int
    {
        return $buyer?->is_b2b ? intdiv($this->net_cents * 85 + 50, 100) : $this->net_cents;
    }
}
