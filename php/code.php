<?php

// Prepares editor code for eval: strips the open tag and returns the last expression.

namespace TinkerRs;

final class Code
{
    public static function prepare(string $code): string
    {
        $code = preg_replace_callback(
            '/^(\s*)<\?php\b/i',
            static fn (array $m) => str_repeat("\n", substr_count($m[1], "\n")),
            $code,
            1
        ) ?? $code;

        $rewritten = self::returnLastExpression($code);
        if ($rewritten !== $code && self::parses($rewritten)) {
            return $rewritten;
        }

        return $code;
    }

    private static function parses(string $code): bool
    {
        try {
            token_get_all('<?php '.$code, TOKEN_PARSE);

            return true;
        } catch (\Throwable) {
            return false;
        }
    }

    /** Puts `return` before the last top-level expression statement, and a `;` after any last statement missing one. */
    public static function returnLastExpression(string $code): string
    {
        $tokens = self::significantTokens($code);
        $statement = self::lastStatement($tokens);
        if ($statement === null) {
            return $code;
        }
        [$start, $end, $terminated] = $statement;
        $expression = self::isExpression($tokens, $start);

        if (! $terminated && ($expression || $tokens[$end][1] !== '}')) {
            $after = $tokens[$end][2] + strlen($tokens[$end][1]);
            $code = substr($code, 0, $after).';'.substr($code, $after);
        }
        if (! $expression) {
            return $code;
        }
        $at = $tokens[$start][2];

        return substr($code, 0, $at).'return '.substr($code, $at);
    }

    /** @return list<array{0: ?int, 1: string, 2: int}> token id, text, byte offset in $code */
    private static function significantTokens(string $code): array
    {
        $skip = [T_OPEN_TAG, T_WHITESPACE, T_COMMENT, T_DOC_COMMENT];
        $tokens = [];
        $offset = -6; // length of the '<?php ' prefix
        foreach (token_get_all('<?php '.$code) as $token) {
            [$id, $text] = is_array($token) ? $token : [null, $token];
            if (! in_array($id, $skip, true)) {
                $tokens[] = [$id, $text, $offset];
            }
            $offset += strlen($text);
        }

        return $tokens;
    }

    /** @return array{0: int, 1: int, 2: bool}|null first token, last token, ends with `;` */
    private static function lastStatement(array $tokens): ?array
    {
        $openers = [T_CURLY_OPEN, T_DOLLAR_OPEN_CURLY_BRACES, T_ATTRIBUTE];
        $statements = [];
        $depth = 0;
        $start = null;
        $count = count($tokens);

        for ($i = 0; $i < $count; $i++) {
            [$id, $text] = $tokens[$i];
            $start ??= $i;
            if ($text === '(' || $text === '[' || $text === '{' || in_array($id, $openers, true)) {
                $depth++;
            } elseif ($text === ')' || $text === ']') {
                $depth--;
            } elseif ($text === '}') {
                $depth--;
                if ($depth === 0 && self::isBlockStatement($tokens, $start) && ! self::continuesBlock($tokens, $start, $i + 1)) {
                    $statements[] = [$start, $i, false];
                    $start = null;
                }
            } elseif ($depth === 0 && ($text === ';' || $id === T_CLOSE_TAG)) {
                if ($i > $start) {
                    $statements[] = [$start, $i - 1, true];
                }
                $start = null;
            }
        }
        if ($start !== null) {
            $statements[] = [$start, $count - 1, false];
        }

        return $statements === [] ? null : end($statements);
    }

    private static function isBlockStatement(array $tokens, int $start): bool
    {
        $id = $tokens[$start][0];
        if ($id === T_FUNCTION) {
            // Named declaration, not a closure: `function foo()` / `function &foo()`.
            $next = $tokens[$start + 1] ?? null;
            if ($next !== null && $next[1] === '&') {
                $next = $tokens[$start + 2] ?? null;
            }

            return $next !== null && $next[1] !== '(';
        }

        return $tokens[$start][1] === '{' || in_array($id, self::blockKeywords(), true);
    }

    private static function continuesBlock(array $tokens, int $start, int $next): bool
    {
        $id = $tokens[$next][0] ?? null;
        if ($tokens[$start][0] === T_DO) {
            return $id === T_WHILE;
        }

        return in_array($id, [T_ELSE, T_ELSEIF, T_CATCH, T_FINALLY], true);
    }

    private static function isExpression(array $tokens, int $start): bool
    {
        [$id, $text] = $tokens[$start];
        $nextId = $tokens[$start + 1][0] ?? null;
        $nextText = $tokens[$start + 1][1] ?? '';

        if ($text === '{' || $text === ';' || ($id === T_STRING && $nextText === ':')) {
            return false; // block, empty statement, goto label
        }
        if ($id === T_STATIC) {
            return $nextId !== T_VARIABLE; // `static $x` declares, `static::f()` / `static fn` are expressions
        }
        if ($id === T_FUNCTION) {
            return ! self::isBlockStatement($tokens, $start);
        }
        $statements = [
            T_ECHO, T_PRINT, T_RETURN, T_UNSET, T_GLOBAL, T_USE, T_CONST, T_GOTO, T_BREAK, T_CONTINUE,
            T_THROW, T_EXIT, T_INLINE_HTML, T_OPEN_TAG_WITH_ECHO, T_HALT_COMPILER, T_YIELD, T_YIELD_FROM,
            T_ELSE, T_ELSEIF, T_CATCH, T_FINALLY, T_CASE, T_DEFAULT,
            T_ENDIF, T_ENDFOR, T_ENDFOREACH, T_ENDWHILE, T_ENDSWITCH, T_ENDDECLARE,
        ];

        return ! in_array($id, $statements, true) && ! in_array($id, self::blockKeywords(), true);
    }

    /** @return list<int> */
    private static function blockKeywords(): array
    {
        $ids = [
            T_IF, T_FOR, T_FOREACH, T_WHILE, T_DO, T_SWITCH, T_TRY, T_CLASS, T_INTERFACE, T_TRAIT,
            T_ABSTRACT, T_FINAL, T_NAMESPACE, T_DECLARE, T_ATTRIBUTE,
        ];
        foreach (['T_ENUM', 'T_READONLY'] as $name) {
            if (defined($name)) {
                $ids[] = constant($name);
            }
        }

        return $ids;
    }
}
