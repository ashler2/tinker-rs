<?php

// Introspection mode: answers `introspect` requests about classes until stdin closes. Never runs editor code.

namespace TinkerRs;

final class Introspect
{
    public static ?int $current = null;

    private const RELATIONS = 'hasOne|hasMany|belongsTo|belongsToMany|hasOneThrough|hasManyThrough|morphTo|morphOne|morphMany|morphToMany|morphedByMany';

    public static function loop(array $message): void
    {
        set_error_handler(static fn () => true);
        do {
            if (($message['type'] ?? null) === 'introspect') {
                self::handle($message);
            }
        } while (($message = Io::read()) !== null);
    }

    private static function handle(array $request): void
    {
        $id = (int) ($request['id'] ?? 0);
        self::$current = $id;
        try {
            $class = (string) ($request['class'] ?? '');
            $reply = match ($request['op'] ?? null) {
                'members' => self::members($class, (bool) ($request['static'] ?? false), $request['model'] ?? null),
                'resolve' => ['class' => self::resolve($class)],
                'class_doc' => self::classDoc($class),
                default => throw new \InvalidArgumentException('Unknown op: '.($request['op'] ?? 'none')),
            };
        } catch (\Throwable $e) {
            $reply = ['error' => $e::class.': '.$e->getMessage()];
        }
        self::$current = null;
        Io::write('introspect_result', ['id' => $id] + $reply);
    }

    /** Fatal errors (e.g. a broken class file) still answer the request before PHP exits. */
    public static function fatal(string $message): void
    {
        if (self::$current !== null) {
            Io::write('introspect_result', ['id' => self::$current, 'error' => $message]);
        }
    }

    public static function resolve(string $class): ?string
    {
        $class = ltrim($class, '\\');
        if ($class === '') {
            return null;
        }
        if (class_exists($class) || interface_exists($class) || enum_exists($class) || trait_exists($class)) {
            return (new \ReflectionClass($class))->getName();
        }
        if (! str_contains($class, '\\')) {
            $target = Aliases::resolve($class);
            if ($target !== null && (class_exists($target) || interface_exists($target))) {
                return $target;
            }
        }

        return null;
    }

    private static function members(string $class, bool $static, ?string $model): array
    {
        $fqcn = self::resolve($class) ?? throw new \RuntimeException("Class not found: {$class}");
        $items = [];
        $add = static function (array $item) use (&$items): void {
            $items[$item['kind'].':'.$item['name']] ??= $item;
        };

        $facade = 'Illuminate\Support\Facades\Facade';
        $eloquent = 'Illuminate\Database\Eloquent\Model';
        $builder = 'Illuminate\Database\Eloquent\Builder';

        if ($static && class_exists($facade) && is_subclass_of($fqcn, $facade)) {
            try {
                $root = $fqcn::getFacadeRoot();
            } catch (\Throwable) {
                $root = null;
            }
            if (is_object($root)) {
                array_map($add, self::reflect($root::class, false, true));
            }
            array_map($add, self::docMethods($fqcn));
        }

        if (class_exists($eloquent) && is_subclass_of($fqcn, $eloquent)) {
            if ($static) {
                array_map($add, self::scopes($fqcn));
                array_map($add, self::reflect($fqcn, true));
                array_map($add, self::builderMethods(true));
            } else {
                try {
                    array_map($add, self::columns(self::instance($fqcn)));
                } catch (\Throwable) {
                }
                array_map($add, self::relations($fqcn));
                array_map($add, self::accessors($fqcn));
                array_map($add, self::reflect($fqcn, false));
            }
        } elseif (! $static && ($fqcn === $builder || (class_exists($builder) && is_subclass_of($fqcn, $builder)))) {
            if ($model !== null && ($model = self::resolve($model)) !== null && is_subclass_of($model, $eloquent)) {
                array_map($add, self::scopes($model, false));
            }
            array_map($add, self::reflect($fqcn, false));
            array_map($add, self::builderMethods(false));
        } else {
            array_map($add, self::reflect($fqcn, $static));
        }

        return ['class' => $fqcn, 'items' => array_values($items)];
    }

    /** Public methods, properties and (for `::`) constants of a class. */
    private static function reflect(string $class, bool $static, bool $asStatic = false): array
    {
        $ref = new \ReflectionClass($class);
        $items = [];
        foreach ($ref->getMethods(\ReflectionMethod::IS_PUBLIC) as $method) {
            if ($method->isStatic() !== $static || str_starts_with($method->getName(), '__')) {
                continue;
            }
            $items[] = self::method($method, $static || $asStatic);
        }
        foreach ($ref->getProperties(\ReflectionProperty::IS_PUBLIC) as $property) {
            if ($property->isStatic() !== $static) {
                continue;
            }
            $type = $property->getType();
            $items[] = self::item(($static ? '$' : '').$property->getName(), 'property', $type === null ? null : (string) $type, self::summary($property->getDocComment()), $static);
        }
        if ($static) {
            foreach ($ref->getReflectionConstants(\ReflectionClassConstant::IS_PUBLIC) as $constant) {
                $value = $constant->getValue();
                $detail = is_scalar($value) || $value === null ? var_export($value, true) : get_debug_type($value);
                $items[] = self::item($constant->getName(), 'constant', mb_strimwidth($detail, 0, 60, '…'), self::summary($constant->getDocComment()), true);
            }
        }

        return $items;
    }

    private static function method(\ReflectionMethod $method, bool $static, string $name = '', int $skip = 0): array
    {
        [$summary, $description] = self::docParts($method->getDocComment());

        return self::item($name !== '' ? $name : $method->getName(), 'method', self::signature($method, $skip), $summary, $static, $description);
    }

    private static function item(string $name, string $kind, ?string $detail, ?string $doc, bool $static, ?string $description = null): array
    {
        $item = ['name' => $name, 'kind' => $kind, 'detail' => $detail, 'doc' => $doc, 'static' => $static];

        return $description === null ? $item : $item + ['description' => $description];
    }

    private static function classDoc(string $class): array
    {
        $fqcn = self::resolve($class) ?? throw new \RuntimeException("Class not found: {$class}");
        $ref = new \ReflectionClass($fqcn);
        $kind = match (true) {
            $ref->isInterface() => 'interface',
            $ref->isTrait() => 'trait',
            $ref->isEnum() => 'enum',
            $ref->isAbstract() => 'abstract class',
            $ref->isFinal() => 'final class',
            default => 'class',
        };
        [$doc, $description] = self::docParts($ref->getDocComment());

        return ['class' => $fqcn, 'kind' => $kind, 'doc' => $doc, 'description' => $description];
    }

    public static function signature(\ReflectionFunctionAbstract $function, int $skip = 0): string
    {
        $params = [];
        foreach (array_slice($function->getParameters(), $skip) as $param) {
            $text = $param->hasType() ? $param->getType().' ' : '';
            $text .= ($param->isVariadic() ? '...' : '').($param->isPassedByReference() ? '&' : '').'$'.$param->getName();
            if ($param->isDefaultValueAvailable()) {
                try {
                    $default = $param->isDefaultValueConstant() ? $param->getDefaultValueConstantName() : var_export($param->getDefaultValue(), true);
                    $text .= ' = '.str_replace(["\n", ' ', 'array(', ')'], ['', '', '[', ']'], (string) $default);
                } catch (\Throwable) {
                }
            }
            $params[] = $text;
        }
        $return = $function->hasReturnType() ? ': '.$function->getReturnType() : '';

        return '('.implode(', ', $params).')'.$return;
    }

    private static function summary(string|false $doc): ?string
    {
        return self::docParts($doc)[0];
    }

    /** The docblock's first paragraph and the one after it (shortened), before any tag. */
    private static function docParts(string|false $doc): array
    {
        if ($doc === false) {
            return [null, null];
        }
        $paragraphs = [[]];
        foreach (preg_split('/\R/', $doc) as $line) {
            $line = trim(preg_replace('#^\s*(/\*\*|\*/|\*)#', '', $line));
            if (str_starts_with($line, '@')) {
                break;
            }
            if ($line === '' && end($paragraphs) !== []) {
                if (count($paragraphs) === 2) {
                    break;
                }
                $paragraphs[] = [];
            }
            if ($line !== '' && $line !== '/') {
                $paragraphs[count($paragraphs) - 1][] = rtrim($line, '*/ ');
            }
        }
        $text = static fn (int $i) => ($paragraphs[$i] ?? []) === [] ? null : implode(' ', $paragraphs[$i]);
        $description = $text(1);

        return [$text(0), $description === null ? null : mb_strimwidth($description, 0, 300, '…')];
    }

    /** `@method static` tags on a facade (signatures for methods the root may not reveal). */
    private static function docMethods(string $class): array
    {
        $doc = (new \ReflectionClass($class))->getDocComment();
        if ($doc === false) {
            return [];
        }
        preg_match_all('/@method\s+static\s+(\S+)\s+(\w+)\((.*)\)/', $doc, $matches, PREG_SET_ORDER);

        return array_map(
            static fn (array $m) => self::item($m[2], 'method', '('.$m[3].'): '.ltrim($m[1], '\\'), null, true),
            $matches,
        );
    }

    private static function instance(string $class): ?object
    {
        try {
            return (new \ReflectionClass($class))->isInstantiable() ? new $class : null;
        } catch (\Throwable) {
            return null;
        }
    }

    private static function columns(?object $model): array
    {
        if ($model === null) {
            return [];
        }
        $casts = $model->getCasts();
        $schema = $model->getConnection()->getSchemaBuilder();
        $table = $model->getTable();
        $items = [];
        if (method_exists($schema, 'getColumns')) {
            foreach ($schema->getColumns($table) as $column) {
                $name = (string) $column['name'];
                $detail = ($column['nullable'] ?? false ? '?' : '').($column['type'] ?? $column['type_name'] ?? '');
                if (isset($casts[$name])) {
                    $detail .= ' as '.$casts[$name];
                }
                $comment = $column['comment'] ?? null;
                $items[] = self::item($name, 'column', $detail, $comment === '' ? null : $comment, false);
            }
        } else {
            foreach ($schema->getColumnListing($table) as $name) {
                $items[] = self::item($name, 'column', $casts[$name] ?? null, null, false);
            }
        }

        return $items;
    }

    /** Methods returning a Relation, by return type or (untyped) a `$this->hasMany(` style body. */
    private static function relations(string $class): array
    {
        $relation = 'Illuminate\Database\Eloquent\Relations\Relation';
        $items = [];
        foreach ((new \ReflectionClass($class))->getMethods(\ReflectionMethod::IS_PUBLIC) as $method) {
            if ($method->isStatic() || $method->getNumberOfRequiredParameters() > 0 || str_starts_with($method->getDeclaringClass()->getName(), 'Illuminate\\')) {
                continue;
            }
            $type = $method->getReturnType();
            $name = $type instanceof \ReflectionNamedType ? $type->getName() : null;
            if ($name !== null && (is_a($name, $relation, true))) {
                $items[] = self::item($method->getName(), 'relation', substr($name, (int) strrpos('\\'.$name, '\\')), self::summary($method->getDocComment()), false);
            } elseif ($type === null && ($kind = self::relationInBody($method)) !== null) {
                $items[] = self::item($method->getName(), 'relation', ucfirst($kind), self::summary($method->getDocComment()), false);
            }
        }

        return $items;
    }

    private static function relationInBody(\ReflectionMethod $method): ?string
    {
        $file = $method->getFileName();
        if ($file === false || ! is_file($file)) {
            return null;
        }
        $lines = array_slice(file($file) ?: [], $method->getStartLine() - 1, $method->getEndLine() - $method->getStartLine() + 1);

        return preg_match('/\$this->('.self::RELATIONS.')\(/', implode('', $lines), $m) === 1 ? $m[1] : null;
    }

    /** `getFooAttribute()` and `foo(): Attribute` accessors, as snake_case properties. */
    private static function accessors(string $class): array
    {
        $attribute = 'Illuminate\Database\Eloquent\Casts\Attribute';
        $items = [];
        foreach ((new \ReflectionClass($class))->getMethods() as $method) {
            if (str_starts_with($method->getDeclaringClass()->getName(), 'Illuminate\\')) {
                continue;
            }
            $name = $method->getName();
            $type = $method->getReturnType();
            if (preg_match('/^get(.+)Attribute$/', $name, $m) === 1) {
                $items[] = self::item(self::snake($m[1]), 'property', $type === null ? 'accessor' : (string) $type, self::summary($method->getDocComment()), false);
            } elseif ($type instanceof \ReflectionNamedType && $type->getName() === $attribute) {
                $items[] = self::item(self::snake($name), 'property', 'attribute', self::summary($method->getDocComment()), false);
            }
        }

        return $items;
    }

    /** `scopeFoo($query, ...)` as `foo(...)` and `#[Scope]` methods. */
    private static function scopes(string $class, bool $static = true): array
    {
        $items = [];
        foreach ((new \ReflectionClass($class))->getMethods() as $method) {
            $name = $method->getName();
            if (preg_match('/^scope(.+)$/', $name, $m) === 1 && $method->isPublic()) {
                $items[] = self::scope($method, lcfirst($m[1]), $static);
            } elseif ($method->getAttributes('Illuminate\Database\Eloquent\Attributes\Scope') !== []) {
                $items[] = self::scope($method, $name, $static);
            }
        }

        return $items;
    }

    private static function scope(\ReflectionMethod $method, string $name, bool $static): array
    {
        return ['kind' => 'scope'] + self::method($method, $static, $name, 1);
    }

    /** Public Eloquent + query builder methods, which models forward to (`User::where(...)`). */
    private static function builderMethods(bool $static): array
    {
        $items = [];
        foreach (['Illuminate\Database\Eloquent\Builder', 'Illuminate\Database\Query\Builder'] as $class) {
            if (! class_exists($class)) {
                continue;
            }
            foreach ((new \ReflectionClass($class))->getMethods(\ReflectionMethod::IS_PUBLIC) as $method) {
                if (! $method->isStatic() && ! str_starts_with($method->getName(), '__')) {
                    $items[] = self::method($method, $static);
                }
            }
        }

        return $items;
    }

    private static function snake(string $name): string
    {
        return strtolower(preg_replace('/(?<!^)[A-Z]/', '_$0', $name));
    }
}
