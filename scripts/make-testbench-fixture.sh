#!/usr/bin/env bash
# Creates a tiny Laravel package at target/fixtures/testbench for integration tests: requires
# orchestra/testbench, registers Fixture\FooServiceProvider through testbench.yaml and uses an
# in-memory SQLite workbench database. Safe to re-run: dependencies are only installed once.
#
# Overrides: TINKER_PHP (php binary), TINKER_COMPOSER (composer script/phar).
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
dir="$root/target/fixtures/testbench"
herd_bin="$HOME/Library/Application Support/Herd/bin"
php="${TINKER_PHP:-$herd_bin/php}"
composer="${TINKER_COMPOSER:-$herd_bin/composer}"

[[ -x "$php" ]] || { echo "PHP not found at $php (set TINKER_PHP)" >&2; exit 1; }
[[ -f "$composer" ]] || { echo "Composer not found at $composer (set TINKER_COMPOSER)" >&2; exit 1; }

mkdir -p "$dir/src"
cd "$dir"

cat > composer.json <<'JSON'
{
    "name": "fixture/foo",
    "type": "library",
    "autoload": {"psr-4": {"Fixture\\": "src/"}},
    "require-dev": {"orchestra/testbench": "*"},
    "minimum-stability": "stable",
    "config": {"sort-packages": true}
}
JSON

cat > src/FooServiceProvider.php <<'PHP'
<?php

namespace Fixture;

use Illuminate\Support\ServiceProvider;

class FooServiceProvider extends ServiceProvider
{
    public function register(): void
    {
        $this->app->singleton('fixture.foo', fn () => 'foo');
    }
}
PHP

cat > testbench.yaml <<'YAML'
providers:
  - Fixture\FooServiceProvider

env:
  - APP_ENV=testing
  - DB_CONNECTION=sqlite
  - DB_DATABASE=:memory:
YAML

if [[ ! -f vendor/autoload.php ]]; then
    echo "Installing orchestra/testbench in $dir"
    # Run Composer through our PHP: its shebang would pick whatever `php` is first on PATH.
    "$php" "$composer" update --no-interaction --prefer-dist --quiet
else
    "$php" "$composer" dump-autoload --quiet
fi

version="$("$php" -r 'require "vendor/autoload.php"; echo Composer\InstalledVersions::getPrettyVersion("orchestra/testbench-core");')"
echo "Fixture ready: $dir (testbench-core $version)"
