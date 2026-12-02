<?php

// Entry point: config -> boot driver -> `ready` -> one `run` -> events -> `done`, or introspection requests.

namespace TinkerRs;

final class Runner
{
    private static string $phase = 'boot';

    private static float $runStarted = 0.0;

    public static function main(): void
    {
        $started = hrtime(true);
        ini_set('display_errors', 'stderr');
        ini_set('log_errors', '0');
        error_reporting(E_ALL);
        // Registered before any driver boots, so it runs first and can stop the framework's own handlers.
        register_shutdown_function([self::class, 'shutdown']);

        Capture::$runnerFile = __FILE__;
        Capture::$userFile = self::evaluate();

        $config = Io::read();
        if ($config === null || ($config['type'] ?? null) !== 'config') {
            fwrite(STDERR, "tinker-rs: expected a config message\n");
            exit(2);
        }
        Capture::$limits = (array) ($config['limits'] ?? []);
        $project = isset($config['project']) ? rtrim((string) $config['project'], '/\\') : null;

        // Vendor deprecations during boot are noise (e.g. a newer PHP than the framework expects).
        set_error_handler(static fn (int $level) => ($level & (E_DEPRECATED | E_USER_DEPRECATED)) !== 0);
        try {
            if ($project !== null && $project !== '') {
                if (! is_dir($project) || ! @chdir($project)) {
                    throw new \RuntimeException("Project directory not found: {$project}");
                }
            }
            $driver = Driver::select($project, $config['driver'] ?? null);
            $driver->boot((string) $project);
            $framework = $driver->framework();
            // Before Capture::install, so the `migrated` check doesn't show up as a query.
            $testbench = $driver->testbench();
        } catch (\Throwable $e) {
            Io::emit('error', ['phase' => 'boot', 'fatal' => false, 'exception' => Capture::throwable($e)]);
            self::$phase = 'done';
            exit(1);
        }
        Capture::install($driver->app);
        Aliases::register((string) $project);
        ini_set('display_errors', 'stderr');

        Io::emit('ready', [
            'driver' => $driver::name(),
            'framework' => $framework,
            'php' => PHP_VERSION,
            'boot_ms' => (hrtime(true) - $started) / 1e6,
            'project' => $project,
            'pid' => getmypid(),
            'app_env' => $driver->appEnv(),
            'database' => $driver->database(),
            'testbench' => $testbench,
        ]);
        self::$phase = 'ready';

        $run = Io::read();
        if (($run['type'] ?? null) === 'introspect') {
            self::$phase = 'introspect';
            Introspect::loop($run);
            self::$phase = 'done';
            exit(0);
        }
        if ($run === null || ($run['type'] ?? null) !== 'run') {
            self::$phase = 'done';
            exit(0);
        }
        self::run((string) ($run['code'] ?? ''));
    }

    private static function run(string $code): void
    {
        $code = Code::prepare($code);
        if (function_exists('memory_reset_peak_usage')) {
            memory_reset_peak_usage();
        }
        self::$phase = 'run';
        Output::start();
        self::$runStarted = hrtime(true);
        try {
            $result = self::evaluate($code);
            $error = null;
        } catch (\Throwable $e) {
            $error = $e;
        }
        $duration = self::elapsed();
        Output::stop();

        if ($error === null) {
            Io::emit('result', ['value' => Capture::serialize($result)]);
        } else {
            Io::emit('error', ['phase' => 'run', 'fatal' => false, 'exception' => Capture::throwable($error)]);
        }
        self::done($error === null ? 'ok' : 'error', $duration);
    }

    /**
     * Evaluates editor code with no variables in scope. Called without arguments it returns the
     * pseudo file name PHP gives that code: both evals sit on one line, so the names match.
     */
    private static function evaluate(): mixed
    {
        return func_num_args() > 0 ? eval(func_get_arg(0)) : eval('return __FILE__;');
    }

    private static function elapsed(): float
    {
        return (hrtime(true) - self::$runStarted) / 1e6;
    }

    private static function done(string $status, float $duration): void
    {
        self::$phase = 'done';
        Io::emit('done', [
            'status' => $status,
            'duration_ms' => $duration,
            'memory_peak' => memory_get_peak_usage(),
        ]);
    }

    /** Handles exit()/dd() and fatal errors during boot or run. */
    public static function shutdown(): void
    {
        if (self::$phase === 'done' || self::$phase === 'ready') {
            return;
        }
        if (self::$phase === 'introspect') {
            $error = error_get_last();
            Introspect::fatal($error === null ? 'PHP exited' : $error['message']);
            exit;
        }
        ini_set('memory_limit', '-1');
        $duration = self::elapsed();
        Output::stop();

        $error = error_get_last();
        $fatal = E_ERROR | E_PARSE | E_CORE_ERROR | E_COMPILE_ERROR | E_USER_ERROR | E_RECOVERABLE_ERROR;
        if ($error !== null && ($error['type'] & $fatal) !== 0) {
            Io::emit('error', ['phase' => self::$phase, 'fatal' => true, 'exception' => [
                'class' => 'FatalError',
                'message' => str_replace(Capture::$userFile, 'editor code', $error['message']),
                'code' => (string) $error['type'],
            ] + Capture::location($error['file'], $error['line']) + ['frames' => []]]);
            $status = 'error';
        } else {
            $status = 'exit';
        }
        if (self::$phase === 'run') {
            self::done($status, $duration);
        }
        // Skip the framework's shutdown handlers: they would print their own error report.
        exit;
    }
}

Runner::main();
