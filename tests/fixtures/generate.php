<?php

// Runs the real `cast_array()` helper of a Laravel application over a table of casts, values and modes and writes what it answers.
//
//   APP=/path/to/laravel/app php tests/fixtures/generate.php
//
// The result is `php_cast_oracle.json`, which tests/oracle.rs replays against this crate.

$app = getenv('APP');

if (! $app) {
    fwrite(STDERR, "Set APP to the Laravel backend to run against.\n");
    exit(1);
}

require $app . '/vendor/autoload.php';

$laravel = require $app . '/bootstrap/app.php';
$laravel->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();

// The patterns the Rust side configures: the date and date-time `value` formats.
config(['query_builder_custom.dates.value.date' => 'd/m/Y', 'query_builder_custom.dates.value.dateTime' => 'd/m/Y H:i']);

$casts = [
    'integer', 'int', 'float', 'double', 'real', 'string', 'boolean', 'bool',
    'decimal', 'decimal:0', 'decimal:2', 'decimal:3',
    'array', 'json', 'json:unicode', 'collection', 'object',
    'date', 'date:true', 'date_parsed', 'date_month_year',
    'ReynoTECH\\QueryBuilderCustom\\Casts\\DateCast:true,d.m.Y,d.m.Y',
    'ReynoTECH\\QueryBuilderCustom\\Casts\\DateCast:false,d.m.Y',
    'ReynoTECH\\QueryBuilderCustom\\Casts\\DateCast:true,m/Y,m/Y,1',
    'ReynoTECH\\QueryBuilderCustom\\Casts\\DateTimeCast',
    'ReynoTECH\\QueryBuilderCustom\\Casts\\DateTimeCast:true,d/m/Y H:i,d/m/Y H:i',
];

$values = [
    null, '', '0', '1', '5', '-5', '1.5', '2.5', '1.005', '-1.005', '12abc', 'abc', ' 7', '1e3', '.5',
    'true', 'false', 'yes', 'on', 'no', 'off', 'TRUE',
    0, 1, 2, -3, 1.5, 0.0, 10.0, 1.9, true, false,
    [], ['a'], ['a' => 1], ['n' => "a/b é"],
    '[1,2]', '{"a":"é/x"}', 'null', 'not json',
    '2026-01-31', '2026-01-31 10:05:00', '2026-01-31T10:05:00', '2026-01-31T10:05:00Z', '2026-01-31T10:05:00-06:00',
    '2026/01/31', '31/01/2026', '31/01/2026 10:05', '01/2026', '13/2026', 'never',
    '1769853600', '1769853600000', 1769853600,
];

$cases = [];

foreach ($casts as $cast) {
    foreach ($values as $value) {
        foreach (['get', 'set'] as $mode) {
            $case = ['cast' => $cast, 'mode' => $mode, 'value' => $value];

            try {
                $result = cast_array(['v' => $cast], ['v' => $value], $mode)['v'];
                $case['result'] = json_decode(json_encode($result), true);
            } catch (Throwable $error) {
                $case['error'] = class_basename($error);
            }

            $cases[] = $case;
        }
    }
}

file_put_contents(__DIR__ . '/php_cast_oracle.json', json_encode($cases, JSON_PRETTY_PRINT | JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_SLASHES) . "\n");

echo count($cases), " cases\n";
