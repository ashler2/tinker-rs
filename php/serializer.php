<?php

// PHP value -> JSON tree (`Node` in PROTOCOL.md).

namespace TinkerRs;

final class Serializer
{
    /** @var array<int, true> objects already expanded in this tree, by spl_object_id */
    private array $seen = [];

    private int $nodes = 0;

    private int $budget = 0;

    /** Node budget per row when the top-level value is a list (tables of models, arrays...). */
    private const ROW_NODES = 40;

    public function __construct(
        private int $maxDepth = 10,
        private int $maxItems = 200,
        private int $maxString = 10000,
        private int $maxNodes = 5000,
        private int $maxRows = 5000,
    ) {}

    public static function fromLimits(array $limits): self
    {
        return new self(
            (int) ($limits['max_depth'] ?? 10),
            (int) ($limits['max_items'] ?? 200),
            (int) ($limits['max_string'] ?? 10000),
            (int) ($limits['max_nodes'] ?? 5000),
            (int) ($limits['max_rows'] ?? 5000),
        );
    }

    /** Serialises one top-level value; each call starts a fresh tree (own cycle ids and budget). */
    public function serialize(mixed $value): array
    {
        $this->seen = [];
        $this->nodes = 0;
        $this->budget = self::isList($value) ? max($this->maxNodes, $this->maxRows * self::ROW_NODES) : $this->maxNodes;

        return $this->node($value, 0);
    }

    private static function isList(mixed $value): bool
    {
        return match (true) {
            is_array($value) => array_is_list($value),
            $value instanceof \Illuminate\Support\Collection => array_is_list($value->all()),
            default => false,
        };
    }

    private function node(mixed $value, int $depth): array
    {
        $this->nodes++;

        return match (true) {
            $value === null => ['t' => 'null'],
            is_bool($value) => ['t' => 'bool', 'v' => $value],
            is_int($value) => ['t' => 'int', 'v' => $value],
            is_float($value) => ['t' => 'float', 'v' => self::float($value)],
            is_string($value) => $this->string($value),
            is_array($value) => ['t' => 'array'] + $this->items($value, $depth, array_is_list($value)),
            is_object($value) => $this->object($value, $depth),
            default => ['t' => 'resource', 'kind' => is_resource($value) ? get_resource_type($value) : 'closed', 'id' => (int) $value],
        };
    }

    private static function float(float $value): string
    {
        return match (true) {
            is_nan($value) => 'NAN',
            is_infinite($value) => $value > 0 ? 'INF' : '-INF',
            default => var_export($value, true),
        };
    }

    private function string(string $value): array
    {
        $node = ['t' => 'string', 'v' => $value, 'len' => strlen($value)];
        if (strlen($value) > $this->maxString) {
            $node['v'] = function_exists('mb_strcut') ? mb_strcut($value, 0, $this->maxString, 'UTF-8') : substr($value, 0, $this->maxString);
            $node['truncated'] = true;
        }

        return $node;
    }

    private function full(int $depth): bool
    {
        return $depth >= $this->maxDepth || $this->nodes >= $this->budget;
    }

    private function items(array $values, int $depth, bool $list): array
    {
        $node = ['count' => count($values), 'list' => $list, 'items' => []];
        if ($this->full($depth)) {
            $node['truncated'] = $values !== [];

            return $node;
        }
        $cap = $depth === 0 && $list ? $this->maxRows : $this->maxItems;
        $shown = [];
        foreach ($values as $key => $value) {
            if (count($shown) >= $cap || $this->nodes >= $this->budget) {
                $node['truncated'] = true;
                break;
            }
            $shown[] = $value;
            $node['items'][] = ['k' => $key, 'v' => $this->node($value, $depth + 1)];
        }
        if ($list && ($table = self::table($shown)) !== null) {
            $node['table'] = $table;
        }

        return $node;
    }

    /** `{columns, hidden?}` when every row has the same keys; model `$hidden` attributes are kept out of `columns`. */
    private static function table(array $rows): ?array
    {
        $columns = null;
        $hidden = [];
        foreach ($rows as $row) {
            $keys = match (true) {
                is_array($row) && ! array_is_list($row) => array_keys($row),
                $row instanceof \Illuminate\Database\Eloquent\Model => array_keys($row->getAttributes()),
                $row instanceof \stdClass => array_keys(get_object_vars($row)),
                default => null,
            };
            if ($keys === null || $keys === []) {
                return null;
            }
            $keys = array_map('strval', $keys);
            if ($row instanceof \Illuminate\Database\Eloquent\Model) {
                $rowHidden = array_values(array_intersect($keys, $row->getHidden()));
                $hidden = array_values(array_unique([...$hidden, ...$rowHidden]));
                $keys = array_values(array_diff($keys, $rowHidden));
            }
            if ($columns === null) {
                $columns = $keys;
            } elseif (count($keys) !== count($columns) || array_diff($keys, $columns) !== []) {
                return null;
            }
        }
        if ($columns === null || $columns === []) {
            return null;
        }

        return $hidden === [] ? ['columns' => $columns] : ['columns' => $columns, 'hidden' => $hidden];
    }

    private function object(object $value, int $depth): array
    {
        $class = get_class($value);
        $id = spl_object_id($value);

        if ($value instanceof \Closure) {
            return $this->closure($value, $id);
        }
        if ($value instanceof \UnitEnum) {
            $node = ['t' => 'enum', 'class' => $class, 'case' => $value->name];
            if ($value instanceof \BackedEnum) {
                $node['value'] = $this->node($value->value, $depth + 1);
            }

            return $node;
        }
        if ($value instanceof \DateTimeInterface) {
            return ['t' => 'datetime', 'class' => $class, 'v' => $value->format('Y-m-d H:i:s.u'), 'tz' => $value->getTimezone()->getName()];
        }
        if (isset($this->seen[$id])) {
            return ['t' => 'ref', 'class' => $class, 'id' => $id];
        }
        $full = $this->full($depth);
        if (! $full) {
            $this->seen[$id] = true;
        }

        if ($value instanceof \Illuminate\Database\Eloquent\Model) {
            $node = ['t' => 'model', 'class' => $class, 'id' => $id, 'exists' => $value->exists];
            if ($full) {
                return $node + ['attributes' => [], 'relations' => [], 'truncated' => true];
            }
            $all = $value->getAttributes();
            $hiddenKeys = array_flip($value->getHidden());
            $attributes = $this->items(array_diff_key($all, $hiddenKeys), $depth, false);
            $hidden = $this->items(array_intersect_key($all, $hiddenKeys), $depth, false);
            $relations = $this->items($value->getRelations(), $depth, false);
            $node += ['attributes' => $attributes['items'], 'relations' => $relations['items']];
            if ($hidden['items'] !== []) {
                $node['hidden'] = $hidden['items'];
            }

            return $node + [
                'truncated' => ($attributes['truncated'] ?? false) || ($hidden['truncated'] ?? false) || ($relations['truncated'] ?? false),
            ];
        }
        if ($value instanceof \Illuminate\Support\Collection) {
            $all = $value->all();

            return ['t' => 'collection', 'class' => $class, 'id' => $id] + $this->items($all, $depth, array_is_list($all));
        }

        $node = ['t' => 'object', 'class' => $class, 'id' => $id, 'props' => []];
        $props = get_mangled_object_vars($value);
        if ($full) {
            $node['truncated'] = $props !== [];

            return $node;
        }
        foreach ($props as $key => $prop) {
            if (count($node['props']) >= $this->maxItems || $this->nodes >= $this->budget) {
                $node['truncated'] = true;
                break;
            }
            $node['props'][] = self::propName((string) $key, $class) + ['v' => $this->node($prop, $depth + 1)];
        }

        return $node;
    }

    /** Decodes "\0Class\0name" (private) and "\0*\0name" (protected) keys. */
    private static function propName(string $key, string $class): array
    {
        if ($key === '' || $key[0] !== "\0") {
            return ['name' => $key, 'vis' => 'public'];
        }
        [, $owner, $name] = explode("\0", $key, 3) + ['', '', ''];
        if ($owner === '*') {
            return ['name' => $name, 'vis' => 'protected'];
        }
        $prop = ['name' => $name, 'vis' => 'private'];
        if ($owner !== $class) {
            $prop['owner'] = $owner;
        }

        return $prop;
    }

    private function closure(\Closure $closure, int $id): array
    {
        $reflection = new \ReflectionFunction($closure);
        $params = array_map(static function (\ReflectionParameter $p): string {
            $type = $p->hasType() ? $p->getType().' ' : '';

            return $type.($p->isVariadic() ? '...' : '').'$'.$p->getName();
        }, $reflection->getParameters());

        $node = ['t' => 'closure', 'id' => $id, 'params' => implode(', ', $params)];
        if (! str_contains($reflection->getName(), '{closure')) {
            $node['name'] = $reflection->getName();
        }
        if ($reflection->getFileName() !== false) {
            $node += Capture::location($reflection->getFileName(), (int) $reflection->getStartLine());
        }
        if (($bound = $reflection->getClosureThis()) !== null) {
            $node['this'] = get_class($bound);
        }

        return $node;
    }
}
