<?php

use Illuminate\Foundation\Application;
use Illuminate\Foundation\Configuration\Exceptions;

return Application::configure(basePath: dirname(__DIR__))
    // Without a prefix the route is /price. Laravel's default would make it /api/price.
    ->withRouting(api: __DIR__.'/../routes/api.php', apiPrefix: '')
    ->withMiddleware()
    ->withExceptions(function (Exceptions $exceptions): void {
        // Every error that Laravel handles gets a JSON answer. By default, Laravel answers in JSON
        // only when the caller asks for it, and redirects any other caller whose order is not
        // valid.
        $exceptions->shouldRenderJsonWhen(fn (): bool => true);
    })
    ->create();
