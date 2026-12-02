<?php

namespace Oxidize;

/**
 * Edits to the Rust app's source that both oxidize:install and oxidize:doctor --fix make.
 */
class RustApp
{
    /** Whether src/app.rs registers OxidizeServiceProvider. */
    public static function hasProvider(string $rust): bool
    {
        $file = $rust.'/src/app.rs';

        return is_file($file) && str_contains((string) file_get_contents($file), 'OxidizeServiceProvider');
    }

    /**
     * Registers OxidizeServiceProvider and PhpAuthServiceProvider::<User> in src/app.rs, inside
     * an existing with_providers() or in a new one after Application::configure().
     *
     * @return bool Whether the file changed.
     */
    public static function registerProviders(string $rust): bool
    {
        $file = $rust.'/src/app.rs';
        if (! is_file($file) || self::hasProvider($rust)) {
            return false;
        }

        $source = (string) file_get_contents($file);
        $providers = "providers.add(oxidize_laravel::OxidizeServiceProvider);\n"
            ."            providers.add(oxidize_laravel::PhpAuthServiceProvider::<User>::new());";

        if (preg_match('/\.with_providers\(\|(\w+)(?:, *_)?\|\s*\{/', $source, $match, PREG_OFFSET_CAPTURE)) {
            $insert = $match[0][1] + strlen($match[0][0]);
            $source = substr($source, 0, $insert)."\n            ".str_replace('providers.', $match[1][0].'.', $providers).substr($source, $insert);
        } else {
            $source = preg_replace(
                '/Application::configure\(\)\n/',
                "Application::configure()\n        .with_providers(|providers| {\n            $providers\n        })\n",
                $source,
                1,
            );
        }

        if (! str_contains($source, 'use crate::models::User;')) {
            $source = preg_replace('/^(use [^\n]+;\n)(?!use )/m', "$1use crate::models::User;\n", $source, 1);
        }

        file_put_contents($file, $source);

        return true;
    }

    /**
     * The Rust app's .env as key/value pairs, or [] without one.
     *
     * @return array<string, string|null>
     */
    public static function env(string $rust): array
    {
        $file = $rust.'/.env';
        if (! is_file($file)) {
            return [];
        }

        try {
            return \Dotenv\Dotenv::parse((string) file_get_contents($file));
        } catch (\Throwable) {
            return [];
        }
    }

    /** The oxidize-laravel version in the Rust app's Cargo.lock, or null. */
    public static function crateVersion(string $rust): ?string
    {
        $lock = @file_get_contents($rust.'/Cargo.lock');
        if ($lock !== false && preg_match('/name = "oxidize-laravel"\nversion = "([^"]+)"/', $lock, $match)) {
            return $match[1];
        }

        return null;
    }
}
