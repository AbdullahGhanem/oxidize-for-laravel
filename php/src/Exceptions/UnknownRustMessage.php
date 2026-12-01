<?php

namespace Oxidize\Exceptions;

use RuntimeException;

class UnknownRustMessage extends RuntimeException
{
    public static function named(string $name): self
    {
        return new self("No handler is registered for the Rust message [{$name}]. Register one with Oxidize::handle('{$name}', YourHandler::class).");
    }

    public static function version(mixed $version): self
    {
        return new self('The Rust message uses envelope version ['.json_encode($version).'], but this version of Oxidize reads version 1.');
    }
}
