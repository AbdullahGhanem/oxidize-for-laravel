<?php

uses(Oxidize\Tests\TestCase::class)->in(__DIR__);

/** Calls one of InstallCommand's private steps on a Rust app directory. */
function runInstallStep(string $method, string $rust): array
{
    $command = new Oxidize\Console\InstallCommand;

    return Closure::bind(function () use ($method, $rust) {
        $this->changes = [];
        $this->input = new Symfony\Component\Console\Input\ArrayInput([], $this->getDefinition());
        $this->{$method}($rust);

        return $this->changes;
    }, $command, Oxidize\Console\InstallCommand::class)();
}
