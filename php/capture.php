<?php

// dump() cards, SQL queries, warnings and exceptions, each tagged with the editor line.

namespace TinkerRs;

final class Capture
{
    /** Pseudo file name PHP gives the eval'd editor code. */
    public static string $userFile = '';

    /** Pseudo file name of this runner (frames from here on are ours, not the user's). */
    public static string $runnerFile = '';

    public static array $limits = [];

    public static function serialize(mixed $value): array
    {
        return Serializer::fromLimits(self::$limits)->serialize($value);
    }

    public static function location(?string $file, ?int $line): array
    {
        if ($file === null || $file === '') {
            return [];
        }
        if ($file === self::$userFile) {
            return ['editor_line' => $line];
        }

        return ['file' => $file, 'line' => $line];
    }

    /** Innermost editor line in a backtrace, if the call came from editor code. */
    public static function editorLine(array $trace): ?int
    {
        foreach ($trace as $frame) {
            if (($frame['file'] ?? null) === self::$userFile) {
                return $frame['line'] ?? null;
            }
        }

        return null;
    }

    public static function install(?object $app): void
    {
        set_error_handler([self::class, 'handleError']);

        if (class_exists(\Symfony\Component\VarDumper\VarDumper::class)) {
            \Symfony\Component\VarDumper\VarDumper::setHandler(
                static fn (mixed $var, ?string $label = null) => self::dump($var, $label)
            );
        }
        // Global fallbacks when symfony/var-dumper isn't installed.
        if (! function_exists('dump')) {
            eval('function dump(mixed ...$vars): mixed { foreach ($vars as $k => $v) { \TinkerRs\Capture::dump($v, is_string($k) ? $k : null); } return $vars === [] ? null : reset($vars); }');
        }
        if (! function_exists('dd')) {
            eval('function dd(mixed ...$vars): never { foreach ($vars as $k => $v) { \TinkerRs\Capture::dump($v, is_string($k) ? $k : null); } exit(1); }');
        }

        if ($app !== null && class_exists(\Illuminate\Database\Events\QueryExecuted::class)) {
            try {
                $events = $app->make('events');
                $events->listen(
                    \Illuminate\Database\Events\QueryExecuted::class,
                    static fn ($query) => self::query($query)
                );
                $events->listen(
                    \Illuminate\Log\Events\MessageLogged::class,
                    static fn ($logged) => self::log($logged, $app)
                );
            } catch (\Throwable) {
                // No events/database in this app: no query list.
            }
        }
    }

    public static function log(object $logged, object $app): void
    {
        $trace = debug_backtrace(DEBUG_BACKTRACE_IGNORE_ARGS | DEBUG_BACKTRACE_PROVIDE_OBJECT);
        Io::emit('log', [
            'level' => (string) $logged->level,
            'message' => is_string($logged->message) ? $logged->message : json_encode($logged->message),
            'channel' => self::logChannel($trace, $app),
            'line' => self::editorLine($trace),
        ]);
    }

    /** Name of the channel whose Logger fired the event (MessageLogged doesn't carry it). */
    private static function logChannel(array $trace, object $app): ?string
    {
        try {
            $manager = $app->make('log');
            foreach ($trace as $frame) {
                if (($frame['object'] ?? null) instanceof \Illuminate\Log\Logger) {
                    $name = array_search($frame['object'], $manager->getChannels(), true);
                    if (is_string($name)) {
                        return $name;
                    }
                    break;
                }
            }
            $default = $manager->getDefaultDriver();

            return is_string($default) ? $default : null;
        } catch (\Throwable) {
            return null;
        }
    }

    public static function dump(mixed $var, ?string $label = null): void
    {
        $trace = debug_backtrace(DEBUG_BACKTRACE_IGNORE_ARGS);
        $event = ['value' => self::serialize($var), 'line' => self::editorLine($trace)];
        if ($label !== null) {
            $event['label'] = $label;
        }
        // Call site of dump()/dd(), when it's in project code rather than the editor.
        foreach ($trace as $frame) {
            if (! isset($frame['class']) && in_array($frame['function'], ['dump', 'dd'], true)) {
                $file = $frame['file'] ?? null;
                if ($file !== null && $file !== self::$userFile) {
                    $event['file'] = $file;
                    $event['file_line'] = $frame['line'] ?? null;
                }
                break;
            }
        }
        Io::emit('dump', $event);
    }

    public static function query(object $query): void
    {
        try {
            $bindings = $query->connection->prepareBindings($query->bindings);
        } catch (\Throwable) {
            $bindings = $query->bindings;
        }
        $event = [
            'sql' => $query->sql,
            'bindings' => array_map([self::class, 'serialize'], array_values($bindings)),
            'time_ms' => (float) $query->time,
            'connection' => $query->connectionName ?? null,
            'line' => self::editorLine(debug_backtrace(DEBUG_BACKTRACE_IGNORE_ARGS)),
        ];
        if (method_exists($query, 'toRawSql')) {
            try {
                $event['raw_sql'] = $query->toRawSql();
            } catch (\Throwable) {
            }
        }
        Io::emit('query', $event);
    }

    public static function handleError(int $level, string $message, string $file = '', int $line = 0): bool
    {
        if (! (error_reporting() & $level)) {
            return true; // silenced with @
        }
        $deprecation = ($level & (E_DEPRECATED | E_USER_DEPRECATED)) !== 0;
        if ($deprecation && $file !== self::$userFile) {
            return true; // vendor deprecations are noise
        }
        Io::emit('warning', [
            'level' => self::levelName($level),
            'message' => $message,
        ] + self::location($file, $line) + [
            'editor_line' => $file === self::$userFile ? $line : self::editorLine(debug_backtrace(DEBUG_BACKTRACE_IGNORE_ARGS)),
        ]);

        return true;
    }

    public static function levelName(int $level): string
    {
        return match (true) {
            ($level & (E_DEPRECATED | E_USER_DEPRECATED)) !== 0 => 'deprecated',
            ($level & (E_NOTICE | E_USER_NOTICE)) !== 0 => 'notice',
            ($level & (E_WARNING | E_USER_WARNING | E_CORE_WARNING | E_COMPILE_WARNING)) !== 0 => 'warning',
            default => 'error',
        };
    }

    public static function throwable(\Throwable $e, int $depth = 0): array
    {
        $frames = self::frames($e->getTrace());
        $data = [
            'class' => get_class($e),
            'message' => $e->getMessage(),
            'code' => (string) $e->getCode(),
        ] + self::location($e->getFile(), $e->getLine());
        // Thrown from project/vendor code: point at the editor line that led there.
        $data['editor_line'] ??= self::editorLine($e->getTrace());
        $data['frames'] = $frames;
        if (($previous = $e->getPrevious()) !== null && $depth < 5) {
            $data['previous'] = self::throwable($previous, $depth + 1);
        }

        return $data;
    }

    /** Stack frames down to the editor code; the runner's own frames are dropped. */
    public static function frames(array $trace): array
    {
        $frames = [];
        foreach ($trace as $frame) {
            $file = $frame['file'] ?? null;
            if ($file === self::$runnerFile) {
                break;
            }
            $call = ($frame['class'] ?? '').($frame['type'] ?? '').$frame['function'];
            $frames[] = ['call' => $call, 'vendor' => $file !== null && str_contains($file, DIRECTORY_SEPARATOR.'vendor'.DIRECTORY_SEPARATOR)]
                + self::location($file, $frame['line'] ?? null);
        }

        return $frames;
    }
}
