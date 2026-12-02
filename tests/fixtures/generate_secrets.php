<?php

// Encrypts and hashes with a real Laravel application, with a fixed key, for tests/secrets.rs to read.
//
//   APP=/path/to/laravel/app php tests/fixtures/generate_secrets.php

$app = getenv('APP');

if (! $app) {
    fwrite(STDERR, "Set APP to the Laravel backend to run against.\n");
    exit(1);
}

require $app . '/vendor/autoload.php';

$key = str_repeat('k', 32);
$encrypter = new Illuminate\Encryption\Encrypter($key, 'AES-256-CBC');

file_put_contents(__DIR__ . '/php_secrets.json', json_encode([
    'key' => 'base64:' . base64_encode($key),
    'text' => $encrypter->encryptString('hello'),
    'empty' => $encrypter->encryptString(''),
    // `encrypted:array`: Laravel encrypts the `json_encode` text.
    'array' => $encrypter->encryptString(json_encode(['n' => "a/b é", 'list' => [1, 2]])),
    'collection' => $encrypter->encryptString(json_encode([1, 2])),
    'object' => $encrypter->encryptString(json_encode(['a' => 1])),
    'hash' => password_hash('secret', PASSWORD_BCRYPT, ['cost' => 4]),
], JSON_PRETTY_PRINT | JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_SLASHES) . "\n");

echo "ok\n";
