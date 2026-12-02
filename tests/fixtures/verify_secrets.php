<?php

// Opens, with a real Laravel `Encrypter` and `password_verify`, what this crate wrote. tests/secrets.rs runs it.
//
//   APP=/path/to/laravel/app php tests/fixtures/verify_secrets.php '{"key":"base64:..","text":"..",...}'
//
// Only the application's `vendor` directory is used: nothing is booted.

$app = getenv('APP');

if (! $app) {
    fwrite(STDERR, "Set APP to a Laravel application.\n");
    exit(1);
}

require $app . '/vendor/autoload.php';

$written = json_decode($argv[1], true, 512, JSON_THROW_ON_ERROR);
$encrypter = new Illuminate\Encryption\Encrypter(base64_decode(substr($written['key'], strlen('base64:'))), 'AES-256-CBC');

echo json_encode([
    'text' => $encrypter->decryptString($written['text']),
    'empty' => $encrypter->decryptString($written['empty']),
    // `encrypted:array`: what is inside is `json_encode` text.
    'array' => json_decode($encrypter->decryptString($written['array']), true, 512, JSON_THROW_ON_ERROR),
    'hash' => password_verify('secret', $written['hash']),
], JSON_THROW_ON_ERROR);
