<?php

namespace Oxidize\Fixtures;

use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Foundation\Queue\Queueable;

/**
 * A typical application job, dispatched by `oxidize:fixtures` to capture real queue payloads.
 * It carries an Eloquent model and an enum so the payload shows how both are serialized.
 */
class ProcessOrder implements ShouldQueue
{
    use Queueable;

    public $tries = 3;

    public function __construct(
        public Model $user,
        public int $orderId,
        public array $items,
        public float $total,
        public OrderStatus $status,
        public ?string $note = null,
    ) {}

    public function handle(): void
    {
        //
    }
}
