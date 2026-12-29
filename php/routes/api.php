<?php

use App\Http\Controllers\PricingController;
use Illuminate\Support\Facades\Route;

Route::post('/price', [PricingController::class, 'price']);
