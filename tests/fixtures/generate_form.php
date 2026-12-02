<?php

// Runs the real `cast_array()` helper of a Laravel application over an invented book form, with the steps a form
// normalizer puts around it, and writes what PHP stores and shows. tests/form.rs replays it against this crate.
//
//   APP=/path/to/laravel/app php tests/fixtures/generate_form.php
//
// The application provides `cast_array()` and the `date` / `date_month_year` cast aliases. The form is synthetic.

$app = getenv('APP');

if (! $app) {
    fwrite(STDERR, "Set APP to the Laravel backend to run against.\n");
    exit(1);
}

require $app . '/vendor/autoload.php';

$laravel = require $app . '/bootstrap/app.php';
$laravel->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();

config(['query_builder_custom.dates.value.date' => 'd/m/Y', 'query_builder_custom.dates.value.dateTime' => 'd/m/Y H:i']);

$field = fn (string $name, string $type, ?string $cast = null, array $more = []) => [
    'name' => $name,
    'type' => $type,
    ...($cast === null ? [] : ['backend' => ['cast' => $cast]]),
    ...$more,
];

$fields = [
    $field('purchased_on', 'date', 'date:true'),
    $field('renews_on', 'date', 'date:true'),
    $field('checked_on', 'date', 'date:true'),
    $field('pages', 'number'),
    $field('signed', 'cb', 'boolean'),
    $field('sealed', 'cb', 'boolean'),
    $field('boxed', 'cb', 'boolean'),
    $field('indexed', 'cb', 'boolean'),
    $field('reviewed', 'cb', 'boolean'),
    $field('lendable', 'cb', 'boolean'),
    $field('archived', 'cb', 'boolean'),
    $field('illustrated', 'cb', 'boolean'),
    $field('cover', 'img'),
    $field('spine', 'img'),
    $field('notes', 'textarea'),
    $field('binding', 'select', 'string'),
    $field('price', 'number', 'float'),
    $field('printed_month', 'date', 'date:true,m/Y,m/Y,1', ['dateOptions' => ['precision' => 'month']]),
    $field('rating', 'select', 'integer'),
];

$forms = [
    'a form as the screen sends it' => ['purchased_on' => '04/03/2026', 'renews_on' => '04/03/2027', 'checked_on' => '21/07/2025', 'pages' => 320, 'signed' => true, 'sealed' => false, 'binding' => 'hardcover', 'price' => '19.5', 'rating' => '4', 'printed_month' => '11/2024', 'notes' => 'first edition', 'cover' => 'covers/1.jpg'],
    'empty fields' => ['purchased_on' => '', 'pages' => '', 'price' => '', 'rating' => '', 'printed_month' => '', 'signed' => '', 'binding' => ''],
    'nothing typed' => ['purchased_on' => null, 'price' => null, 'rating' => null, 'signed' => null, 'printed_month' => null],
    'dates already stored' => ['purchased_on' => '2026-03-04', 'renews_on' => '2027-03-04 18:30:00', 'printed_month' => '2024-11-01'],
    'booleans as a form sends them' => ['signed' => 'on', 'sealed' => 'false', 'boxed' => 'yes', 'indexed' => 1, 'reviewed' => 0, 'lendable' => '0', 'archived' => 'true', 'illustrated' => 'no'],
    'numbers as text' => ['price' => '250', 'rating' => '5', 'pages' => '12.5', 'binding' => 8],
    'a date that is not one' => ['purchased_on' => '99/99/9999', 'renews_on' => 'soon'],
    'a month on the 31st' => ['printed_month' => '04/2026'],
    'what is not a field' => ['price' => '0.75', 'unknown' => 'x', 'id' => 'drop me'],
];

$names = array_column($fields, 'name');
$monthly = array_column(array_filter($fields, fn (array $field) => ($field['dateOptions']['precision'] ?? null) === 'month'), 'name');
$casts = collect($fields)->pluck('backend.cast', 'name')->filter()->all();
$numbers = ['float' => fn (mixed $value) => (float) $value, 'integer' => fn (mixed $value) => (int) $value];

// A month field becomes the first of the month before the generic cast (`!` zeroes what the format lacks), the rest
// goes through `cast_array`, only declared fields are kept and numbers are numbers.
$normalize = function (array $form) use ($names, $monthly, $casts, $numbers): array {
    foreach ($monthly as $name) {
        if (is_string($form[$name] ?? null) && $form[$name] !== '') {
            try {
                $form[$name] = Carbon\Carbon::createFromFormat('!m/Y', $form[$name])->format('Y-m-d');
            } catch (Throwable) {
            }
        }
    }

    $stored = cast_array(array_diff_key($casts, array_flip($monthly)), $form, 'set');
    $stored = array_intersect_key($stored, array_flip($names));

    foreach ($stored as $name => $value) {
        $number = $numbers[$casts[$name] ?? ''] ?? null;

        if ($number !== null && $value !== null && $value !== '') {
            $stored[$name] = $number($value);
        }
    }

    return $stored;
};

$cases = [];

foreach ($forms as $name => $form) {
    $stored = $normalize($form);
    $cases[] = [
        'name' => $name,
        'form' => $form,
        'stored' => json_decode(json_encode($stored), true),
        'shown' => json_decode(json_encode(cast_array($casts, $stored, 'get')), true),
    ];
}

file_put_contents(__DIR__ . '/php_form.json', json_encode(['fields' => $fields, 'cases' => $cases], JSON_PRETTY_PRINT | JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_SLASHES) . "\n");

echo count($fields), ' fields, ', count($cases), " cases\n";
