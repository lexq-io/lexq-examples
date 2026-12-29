<?php

namespace App\Providers;

use Illuminate\Support\ServiceProvider;
use LexQ\Client;

class AppServiceProvider extends ServiceProvider
{
    public function register(): void
    {
        // php artisan serve, PHP-FPM and Apache's PHP module start each request with new objects,
        // so each request gets a new client. The client's circuit breaker counts failed calls
        // across requests only where the APCu extension is on, because APCu keeps the count in
        // memory that the requests share. Without APCu, the breaker never opens in this service.
        $this->app->singleton(Client::class, fn (): Client => new Client(
            // The API key lives on the server only. It never ships to a browser.
            config()->string('services.lexq.key'),
            baseUrl: config()->string('services.lexq.url'),
        ));
    }
}
