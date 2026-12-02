#!/usr/bin/env bash
# Creates or refreshes a Laravel app at target/fixtures/laravel for integration tests:
# SQLite database, migrated fresh, with 10 seeded users (user1@example.test .. user10@example.test).
# Safe to re-run: the app is only created once; the database is reset every run.
#
# Overrides: TINKER_PHP (php binary), TINKER_COMPOSER (composer script/phar).
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
dir="$root/target/fixtures/laravel"
herd_bin="$HOME/Library/Application Support/Herd/bin"
php="${TINKER_PHP:-$herd_bin/php}"
composer="${TINKER_COMPOSER:-$herd_bin/composer}"
users=10

[[ -x "$php" ]] || { echo "PHP not found at $php (set TINKER_PHP)" >&2; exit 1; }
[[ -f "$composer" ]] || { echo "Composer not found at $composer (set TINKER_COMPOSER)" >&2; exit 1; }

if [[ ! -f "$dir/artisan" ]]; then
    echo "Creating Laravel app in $dir"
    tmp="$dir.tmp"
    rm -rf "$tmp" "$dir"
    mkdir -p "$(dirname "$dir")"
    # Run Composer through our PHP: its shebang would pick whatever `php` is first on PATH.
    "$php" "$composer" create-project laravel/laravel "$tmp" --no-interaction --prefer-dist --quiet
    mv "$tmp" "$dir"
fi

cd "$dir"

# Force SQLite regardless of what the skeleton defaults to.
env_set() {
    if grep -qE "^#? ?$1=" .env; then
        sed -i.bak -E "s|^#? ?$1=.*|$1=$2|" .env && rm -f .env.bak
    else
        echo "$1=$2" >> .env
    fi
}
env_set DB_CONNECTION sqlite
touch database/database.sqlite

cat > database/seeders/FixtureSeeder.php <<PHP
<?php

namespace Database\Seeders;

use App\Models\User;
use Illuminate\Database\Eloquent\Factories\Sequence;
use Illuminate\Database\Seeder;

// Written by tinker-rs scripts/make-laravel-fixture.sh; overwritten on every run.
class FixtureSeeder extends Seeder
{
    public function run(): void
    {
        User::factory()
            ->count($users)
            ->state(new Sequence(fn (Sequence \$s) => [
                'name' => 'User '.(\$s->index + 1),
                'email' => 'user'.(\$s->index + 1).'@example.test',
            ]))
            ->create();
    }
}
PHP

"$php" artisan migrate:fresh --force --seeder='Database\Seeders\FixtureSeeder' --quiet

count="$("$php" -r '$db = new PDO("sqlite:" . $argv[1]); echo $db->query("select count(*) from users")->fetchColumn();' "$dir/database/database.sqlite")"
if [[ "$count" != "$users" ]]; then
    echo "Expected $users users, found $count" >&2
    exit 1
fi

version="$("$php" artisan --version)"
echo "Fixture ready: $dir ($version, $count users)"
