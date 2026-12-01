<?php

namespace Database\Seeders;

use App\Models\User;
use Illuminate\Database\Seeder;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Hash;

class DatabaseSeeder extends Seeder
{
    public function run(): void
    {
        foreach (['buyer@example.com' => true, 'retail@example.com' => false] as $email => $b2b) {
            if (! User::where('email', $email)->exists()) {
                User::forceCreate([
                    'email' => $email,
                    'name' => $b2b ? 'Trade Buyer' : 'Retail Buyer',
                    'password' => Hash::make('oxidize-demo'),
                    'is_b2b' => $b2b,
                ]);
            }
        }

        $families = [
            'Fasteners' => ['Bolt', 'Nut', 'Washer', 'Anchor'],
            'Cutting tools' => ['Drill bit', 'Hole saw', 'End mill', 'Cutting disc'],
            'Safety equipment' => ['Glove', 'Safety glasses', 'Mask', 'Ear plug'],
            'Workshop supplies' => ['Clamp', 'Wrench', 'Caliper', 'Socket'],
        ];
        foreach ($families as $category => $items) {
            DB::table('categories')->insertOrIgnore(['name' => $category]);
            $categoryId = DB::table('categories')->where('name', $category)->value('id');
            foreach ($items as $item) {
                for ($start = 1; $start <= 3125; $start += 500) {
                    $rows = [];
                    for ($variant = $start; $variant <= min($start + 499, 3125); $variant++) {
                        $number = sprintf('%04d', $variant);
                        $rows[] = [
                            'category_id' => $categoryId,
                            'sku' => strtoupper(str_replace(' ', '-', $item)).'-'.$number,
                            'name' => "$item $number",
                            'net_cents' => 1000 + ($variant * 137) % 31000,
                        ];
                    }
                    DB::table('products')->insertOrIgnore($rows);
                }
            }
        }
    }
}
