//! Quantas vezes uma tabela alimenta o resultado de uma consulta.
//!
//! O `table_oid` das colunas diz de qual tabela elas vêm, mas não de qual das
//! ocorrências dela: em `SELECT a.id, b.nome FROM t a JOIN t b …` as duas são
//! `t`, e a grade gravaria o nome de uma linha na outra. Isso só o texto diz.

use sqlparser::ast::{ObjectName, Query, SetExpr, TableFactor, TableWithJoins};
use sqlparser::dialect::PostgreSqlDialect;
use sqlparser::parser::Parser;
use sqlparser::tokenizer::Token;

/// Um CTE visível e quantas vezes ele traz a tabela. `None`: não dá para saber.
type Scope = Vec<(String, Option<usize>)>;

/// `schema.table` entra uma vez só no resultado de `sql`? Consulta que o
/// parser não entende, ou construção desconhecida no `FROM`, é "não".
///
/// Só o `FROM` conta (o da consulta, o das subqueries dele e o dos CTEs): uma
/// subquery no `WHERE` filtra linhas, mas não põe coluna de tabela no resultado.
pub fn is_single_source(sql: &str, schema: &str, table: &str) -> bool {
    let Ok(mut parser) = Parser::new(&PostgreSqlDialect {}).try_with_sql(sql) else {
        return false;
    };
    // `parse_query`, e não `parse_sql`: o `TABLE t` só é aceito por ele
    let Ok(query) = parser.parse_query() else {
        return false;
    };
    if parser.peek_token().token != Token::EOF {
        return false;
    }
    Target { schema, table }.in_query(&query, &Scope::new()) == Some(1)
}

struct Target<'a> {
    schema: &'a str,
    table: &'a str,
}

impl Target<'_> {
    fn in_query(&self, query: &Query, scope: &Scope) -> Option<usize> {
        let mut scope = scope.clone();
        if let Some(with) = &query.with {
            // Num `WITH RECURSIVE` um CTE enxerga também os que vêm depois dele
            if with.recursive {
                let names = with.cte_tables.iter().map(|cte| cte.alias.name.value.clone());
                scope.extend(names.map(|name| (name, None)));
            }
            for cte in &with.cte_tables {
                let name = &cte.alias.name.value;
                let count = if with.recursive {
                    // A referência a si mesmo não soma: as colunas de um CTE
                    // recursivo (uma união) já chegam sem tabela de origem
                    let mut own = scope.clone();
                    own.push((name.clone(), Some(0)));
                    self.in_query(&cte.query, &own)
                } else {
                    self.in_query(&cte.query, &scope)
                };
                scope.push((name.clone(), count));
            }
        }
        self.in_body(&query.body, &scope)
    }

    fn in_body(&self, body: &SetExpr, scope: &Scope) -> Option<usize> {
        match body {
            SetExpr::Select(select) => self.sum(&select.from, scope),
            SetExpr::Query(query) => self.in_query(query, scope),
            SetExpr::SetOperation { left, right, .. } => {
                Some(self.in_body(left, scope)? + self.in_body(right, scope)?)
            }
            SetExpr::Values(_) => Some(0),
            SetExpr::Table(table) => {
                let schema = table.schema_name.as_deref();
                self.in_name(schema, table.table_name.as_deref()?, scope)
            }
            SetExpr::Insert(_) | SetExpr::Update(_) | SetExpr::Delete(_) => None,
        }
    }

    fn sum(&self, from: &[TableWithJoins], scope: &Scope) -> Option<usize> {
        from.iter().map(|item| self.in_joins(item, scope)).sum()
    }

    fn in_joins(&self, item: &TableWithJoins, scope: &Scope) -> Option<usize> {
        let joined = item.joins.iter().map(|join| &join.relation);
        std::iter::once(&item.relation)
            .chain(joined)
            .map(|relation| self.in_relation(relation, scope))
            .sum()
    }

    fn in_relation(&self, relation: &TableFactor, scope: &Scope) -> Option<usize> {
        match relation {
            // Função no FROM (`generate_series(…)`): não é a tabela
            TableFactor::Table { args: Some(_), .. }
            | TableFactor::Function { .. }
            | TableFactor::UNNEST { .. }
            | TableFactor::JsonTable { .. }
            | TableFactor::XmlTable { .. } => Some(0),
            TableFactor::Table { name, .. } => self.in_object_name(name, scope),
            TableFactor::Derived { subquery, .. } => self.in_query(subquery, scope),
            TableFactor::NestedJoin { table_with_joins, .. } => self.in_joins(table_with_joins, scope),
            _ => None,
        }
    }

    fn in_object_name(&self, name: &ObjectName, scope: &Scope) -> Option<usize> {
        let table = name.0.last()?.as_ident()?;
        // O parser não conhece o `FROM ONLY t`: lê uma tabela "ONLY" de apelido "t"
        if table.quote_style.is_none() && table.value.eq_ignore_ascii_case("only") {
            return None;
        }
        let schema = match name.0.len() {
            1 => None,
            len => Some(name.0[len - 2].as_ident()?.value.as_str()),
        };
        self.in_name(schema, &table.value, scope)
    }

    /// Nomes comparados sem maiúsculas: `T` e `t` são a mesma tabela, e tomar
    /// `"T"` por `t` só deixa a consulta sem edição.
    fn in_name(&self, schema: Option<&str>, table: &str, scope: &Scope) -> Option<usize> {
        if schema.is_none() {
            // O CTE mais interno esconde os outros e a tabela de mesmo nome
            let cte = scope.iter().rev().find(|(name, _)| name.eq_ignore_ascii_case(table));
            if let Some((_, count)) = cte {
                return *count;
            }
        }
        let same_schema = schema.is_none_or(|schema| schema.eq_ignore_ascii_case(self.schema));
        Some(usize::from(same_schema && table.eq_ignore_ascii_case(self.table)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn single(sql: &str) -> bool {
        is_single_source(sql, "public", "t")
    }

    #[test]
    fn one_occurrence_is_a_single_source() {
        for sql in [
            "SELECT * FROM t",
            "TABLE t",
            "TABLE public.t",
            "SELECT id FROM public.t AS x WHERE id > 1 ORDER BY id LIMIT 5",
            "SELECT p.* FROM t p JOIN clientes c ON c.id = p.cliente_id",
            "SELECT t.* FROM t, generate_series(1, 3) AS n",
            "SELECT t.* FROM t CROSS JOIN LATERAL unnest(t.tags) AS tag",
            "SELECT a.* FROM t a JOIN outro.t b ON b.id = a.id",
            "SELECT * FROM (SELECT * FROM (SELECT * FROM t) x) y",
            "WITH x AS (SELECT * FROM t) SELECT * FROM x",
            "WITH t AS (SELECT * FROM t) SELECT * FROM t",
            "SELECT * FROM t WHERE id IN (SELECT max(id) FROM t GROUP BY nome)",
            "WITH RECURSIVE a AS (SELECT 1 AS n UNION ALL SELECT n + 1 FROM a WHERE n < 3) \
             SELECT t.* FROM t JOIN a ON a.n = t.id",
        ] {
            assert!(single(sql), "{sql}");
        }
    }

    #[test]
    fn repeated_or_unclear_sources_are_not() {
        for sql in [
            "SELECT a.id, b.nome FROM t a JOIN t b ON b.id = a.ref_id",
            "SELECT a.id, b.nome FROM t a, public.T b",
            "SELECT a.id, b.nome FROM x JOIN (t a CROSS JOIN t b) ON true",
            "SELECT a.id, b.nome FROM t a JOIN (SELECT * FROM t) b ON true",
            "WITH x AS (SELECT * FROM t) SELECT a.id, b.nome FROM x a JOIN x b ON true",
            "WITH x AS (SELECT * FROM t), y AS (SELECT * FROM x) SELECT x.id, y.nome FROM x, y",
            // `a` traz a tabela por `b`, que só é definido depois
            "WITH RECURSIVE a AS (SELECT * FROM b), b AS (SELECT * FROM t) SELECT a.id, b.nome FROM a, b",
            "SELECT a.id, t.nome FROM t a JOIN ONLY t ON t.id = a.ref_id",
            "SELECT * FROM clientes",
            "SELECT * FROM t UNION SELECT * FROM t",
            "SELECT 1; SELECT * FROM t",
            "isto não é SQL",
        ] {
            assert!(!single(sql), "{sql}");
        }
    }
}
