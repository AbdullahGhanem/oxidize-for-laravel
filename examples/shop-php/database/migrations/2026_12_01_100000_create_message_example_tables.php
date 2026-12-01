<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

/**
 * The shop's tables that messages between the PHP and Rust apps write to. The PHP app owns the
 * shared schema, so it creates search_reindexes for the Rust job too.
 */
return new class extends Migration
{
    public function up(): void
    {
        Schema::create('order_confirmations', function (Blueprint $table) {
            $table->id();
            $table->unsignedBigInteger('order_id');
            $table->string('email');
            $table->uuid('message_id');
            $table->unsignedInteger('attempt');
            $table->timestamps();
        });

        Schema::create('search_reindexes', function (Blueprint $table) {
            $table->id();
            $table->string('category');
            $table->unsignedInteger('attempt');
        });
    }

    public function down(): void
    {
        Schema::dropIfExists('search_reindexes');
        Schema::dropIfExists('order_confirmations');
    }
};
