<?php

// Framed input and marked NDJSON output. See PROTOCOL.md.

namespace TinkerRs;

final class Io
{
    public const MARKER = "\x1eTRS ";

    private const JSON_FLAGS = JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_INVALID_UTF8_SUBSTITUTE
        | JSON_PRESERVE_ZERO_FRACTION | JSON_PARTIAL_OUTPUT_ON_ERROR;

    /** Reads one `<length>\n<json>` frame from stdin; null on EOF or bad input. */
    public static function read(): ?array
    {
        $length = fgets(STDIN);
        if ($length === false) {
            return null;
        }
        $body = (int) $length > 0 ? stream_get_contents(STDIN, (int) $length) : '';
        $message = json_decode((string) $body, true);

        return is_array($message) ? $message : null;
    }

    /** Writes one event line, after any user output captured so far. */
    public static function emit(string $type, array $data = []): void
    {
        Output::flush();
        self::write($type, $data);
    }

    public static function write(string $type, array $data): void
    {
        fwrite(STDOUT, self::MARKER.json_encode(['type' => $type] + $data, self::JSON_FLAGS)."\n");
    }
}

/** Captures user output (echo, print, var_dump...) and sends it as `output` events. */
final class Output
{
    private static ?int $level = null;

    public static function start(): void
    {
        ob_start([self::class, 'handle'], 8192);
        self::$level = ob_get_level();
    }

    public static function handle(string $buffer, int $phase): string
    {
        if ($buffer !== '' && ! ($phase & PHP_OUTPUT_HANDLER_CLEAN)) {
            Io::write('output', ['text' => $buffer]);
        }

        return '';
    }

    /** Pushes buffered output out, unless user code has its own buffer open on top of ours. */
    public static function flush(): void
    {
        if (self::$level !== null && ob_get_level() === self::$level) {
            ob_flush();
        }
    }

    public static function stop(): void
    {
        if (self::$level === null) {
            return;
        }
        while (ob_get_level() >= self::$level) {
            if (! ob_end_flush()) {
                break;
            }
        }
        self::$level = null;
    }
}
