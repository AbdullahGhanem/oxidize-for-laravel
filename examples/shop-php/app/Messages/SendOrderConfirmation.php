<?php

namespace App\Messages;

use Illuminate\Support\Facades\DB;
use Oxidize\Jobs\HandleRustMessage;
use RuntimeException;

/**
 * Runs `orders.confirmation` messages from the Rust checkout.
 */
class SendOrderConfirmation
{
    /**
     * @param  array{order_id: int, email: string, fail_times?: int}  $payload
     * @param  array{id: string}  $message
     */
    public function handle(array $payload, array $message, HandleRustMessage $job): void
    {
        // Lets the end-to-end test exercise retries: fail the first few attempts...
        if ($job->attempts() <= ($payload['fail_times'] ?? 0)) {
            throw new RuntimeException("The mail server is down (attempt {$job->attempts()}).");
        }

        DB::table('order_confirmations')->insert([
            'order_id' => $payload['order_id'],
            'email' => $payload['email'],
            'message_id' => $message['id'],
            'attempt' => $job->attempts(),
            'created_at' => now(),
            'updated_at' => now(),
        ]);
    }
}
