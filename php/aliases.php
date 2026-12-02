<?php

// Lets editor code use short class names (`User::count()`) like `artisan tinker` does.

namespace TinkerRs;

final class Aliases
{
    private static string $project = '';

    /** @var array<string, list<string>>|null short name => fully qualified candidates */
    private static ?array $map = null;

    public static function register(string $project): void
    {
        if ($project === '' || ! is_file($project.'/composer.json')) {
            return;
        }
        self::$project = $project;
        spl_autoload_register([self::class, 'load']);
    }

    public static function load(string $class): void
    {
        if (str_contains($class, '\\') || ! self::fromEditor()) {
            return;
        }
        $target = self::resolve($class);
        if ($target !== null && class_exists($target)) {
            class_alias($target, $class);
        }
    }

    public static function resolve(string $short): ?string
    {
        self::$map ??= self::build();
        $candidates = self::$map[strtolower($short)] ?? [];
        if ($candidates === []) {
            return null;
        }
        foreach ($candidates as $candidate) {
            if (str_starts_with($candidate, 'App\\Models\\')) {
                return $candidate;
            }
        }
        usort($candidates, static fn ($a, $b) => substr_count($a, '\\') <=> substr_count($b, '\\') ?: strcmp($a, $b));

        return $candidates[0];
    }

    private static function fromEditor(): bool
    {
        $trace = debug_backtrace(DEBUG_BACKTRACE_IGNORE_ARGS, 3);
        $caller = isset($trace[1]['file']) ? $trace[1] : ($trace[2] ?? []);

        return ($caller['file'] ?? null) === Capture::$userFile;
    }

    /** @return array<string, list<string>> */
    private static function build(): array
    {
        $classes = [];
        $vendor = self::$project.'/vendor/';
        $classmap = self::$project.'/vendor/composer/autoload_classmap.php';
        if (is_file($classmap)) {
            foreach ((array) require $classmap as $class => $file) {
                if (! str_starts_with((string) $file, $vendor)) {
                    $classes[$class] = true;
                }
            }
        }
        foreach (self::psr4Roots() as $prefix => $dirs) {
            foreach ((array) $dirs as $dir) {
                self::scan(self::$project.'/'.trim((string) $dir, '/'), (string) $prefix, $classes);
            }
        }

        $map = [];
        foreach (array_keys($classes) as $class) {
            $short = strtolower(substr($class, (int) strrpos('\\'.$class, '\\')));
            $map[$short][] = $class;
        }

        return $map;
    }

    /** @return array<string, string|list<string>> */
    private static function psr4Roots(): array
    {
        $composer = json_decode((string) @file_get_contents(self::$project.'/composer.json'), true);

        return is_array($composer) ? (array) ($composer['autoload']['psr-4'] ?? []) : [];
    }

    /** @param array<string, true> $classes */
    private static function scan(string $dir, string $prefix, array &$classes): void
    {
        if (! is_dir($dir) || str_contains($dir, '/vendor/')) {
            return;
        }
        $files = new \RecursiveIteratorIterator(
            new \RecursiveDirectoryIterator($dir, \FilesystemIterator::SKIP_DOTS)
        );
        foreach ($files as $file) {
            if ($file->getExtension() !== 'php') {
                continue;
            }
            $relative = substr($file->getPathname(), strlen($dir) + 1, -4);
            if (preg_match('/^[A-Za-z_][A-Za-z0-9_]*(\/[A-Za-z_][A-Za-z0-9_]*)*$/', $relative) === 1) {
                $classes[$prefix.str_replace('/', '\\', $relative)] = true;
            }
        }
    }
}
