<?php

// Framework drivers: detect a project and boot it. First match wins, most specific first.

namespace TinkerRs;

abstract class Driver
{
    /** Booted application container, for drivers that have one (used for the query listener). */
    public ?object $app = null;

    abstract public static function name(): string;

    abstract public static function detect(string $project): bool;

    abstract public function boot(string $project): void;

    /** @return array{name: string, version: string}|null */
    public function framework(): ?array
    {
        return null;
    }

    public function appEnv(): ?string
    {
        try {
            return $this->app !== null && method_exists($this->app, 'environment') ? (string) $this->app->environment() : null;
        } catch (\Throwable) {
            return null;
        }
    }

    /**
     * Default connection's driver and database name, read from config only (never connects).
     *
     * @return array{driver: string, name: ?string}|null
     */
    public function database(): ?array
    {
        try {
            if ($this->app === null || ! $this->app->bound('config')) {
                return null;
            }
            $config = $this->app->make('config');
            $connection = $config->get('database.connections.'.$config->get('database.default'));
            if (! is_array($connection) || ! isset($connection['driver'])) {
                return null;
            }
            $name = $connection['database'] ?? null;
            $name = is_string($name) && $name !== '' ? $name : null;
            if ($name !== null && $connection['driver'] === 'sqlite' && $name !== ':memory:') {
                $name = basename($name);
            }

            return ['driver' => (string) $connection['driver'], 'name' => $name];
        } catch (\Throwable) {
            return null;
        }
    }

    /** @return array{version: string, providers: list<string>, migrated: ?bool}|null */
    public function testbench(): ?array
    {
        return null;
    }

    /** @return list<class-string<Driver>> */
    public static function all(): array
    {
        return [LaravelDriver::class, TestbenchDriver::class, ComposerDriver::class, BareDriver::class];
    }

    public static function select(?string $project, ?string $forced): self
    {
        foreach (self::all() as $driver) {
            if ($forced !== null ? $driver::name() === $forced : $driver::detect((string) $project)) {
                return new $driver;
            }
        }
        if ($forced !== null) {
            throw new \RuntimeException("Unknown driver: {$forced}");
        }

        return new BareDriver;
    }

    protected static function has(string $project, string $path): bool
    {
        return $project !== '' && file_exists($project.'/'.$path);
    }
}

final class LaravelDriver extends Driver
{
    public static function name(): string
    {
        return 'laravel';
    }

    public static function detect(string $project): bool
    {
        return self::has($project, 'bootstrap/app.php') && self::has($project, 'vendor/autoload.php');
    }

    public function boot(string $project): void
    {
        require $project.'/vendor/autoload.php';
        $app = require $project.'/bootstrap/app.php';
        $app->make(\Illuminate\Contracts\Console\Kernel::class)->bootstrap();
        $this->app = $app;
    }

    public function framework(): ?array
    {
        return ['name' => 'Laravel', 'version' => $this->app->version()];
    }
}

/** Laravel packages developed with orchestra/testbench: boot Testbench's skeleton app. */
final class TestbenchDriver extends Driver
{
    public static function name(): string
    {
        return 'testbench';
    }

    public static function detect(string $project): bool
    {
        return self::has($project, 'vendor/orchestra/testbench-core') && self::has($project, 'vendor/autoload.php');
    }

    public function boot(string $project): void
    {
        require $project.'/vendor/autoload.php';
        if (! defined('TESTBENCH_WORKING_PATH')) {
            define('TESTBENCH_WORKING_PATH', $project);
        }
        // Same entry point as `vendor/bin/testbench`: reads testbench.yaml (providers, env, workbench).
        $skeleton = $project.'/vendor/orchestra/testbench-core/laravel/bootstrap/app.php';
        $this->app = file_exists($skeleton)
            ? require $skeleton
            : \Orchestra\Testbench\Foundation\Application::create();
    }

    public function framework(): ?array
    {
        return ['name' => 'Laravel', 'version' => $this->app->version()];
    }

    public function testbench(): ?array
    {
        $version = null;
        foreach (['orchestra/testbench', 'orchestra/testbench-core'] as $package) {
            if (class_exists(\Composer\InstalledVersions::class) && \Composer\InstalledVersions::isInstalled($package)) {
                $version = ltrim((string) \Composer\InstalledVersions::getPrettyVersion($package), 'v');
                break;
            }
        }
        $providers = array_values(array_filter(
            array_keys($this->app->getLoadedProviders()),
            static fn (string $provider) => ! str_starts_with($provider, 'Illuminate\\')
                && ! str_starts_with($provider, 'Orchestra\\')
                && ! str_starts_with($provider, 'App\\'),
        ));
        $migrated = null;
        if ($this->database() !== null) {
            try {
                $migrated = $this->app->make('db')->connection()->getSchemaBuilder()->hasTable('migrations');
            } catch (\Throwable) {
            }
        }

        return ['version' => $version ?? '', 'providers' => $providers, 'migrated' => $migrated];
    }
}

final class ComposerDriver extends Driver
{
    public static function name(): string
    {
        return 'composer';
    }

    public static function detect(string $project): bool
    {
        return self::has($project, 'vendor/autoload.php');
    }

    public function boot(string $project): void
    {
        require $project.'/vendor/autoload.php';
    }
}

final class BareDriver extends Driver
{
    public static function name(): string
    {
        return 'bare';
    }

    public static function detect(string $project): bool
    {
        return true;
    }

    public function boot(string $project): void {}
}
