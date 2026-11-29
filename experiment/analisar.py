#!/usr/bin/env python3
"""Análise estatística de uma rodada do experimento.

    python3 experiment/analisar.py experiment/runs/<rodada>
    python3 experiment/analisar.py experiment/runs/<rodada A> --cenario-b experiment/runs/<rodada B>

Lê o `results.csv` da rodada (e o `perguntas-todas.csv`, para a categoria de
cada pergunta) e grava `analise.json` na pasta da rodada, com:

- acurácia final e na primeira tentativa, com intervalo de Wilson de 95%, por
  paradigma, modelo, idioma e suas combinações (só perguntas com gabarito);
- testes de McNemar exatos (binomial bilateral), pareados por unidade, com
  correção de Bonferroni dentro de cada família de comparações;
- perguntas sem resposta: esclarecimento, resposta em texto e consulta inventada;
- erros, tempos e custos.

Com `--cenario-b PASTA_B`, monta o cenário B (os resultados da rodada A com os
testes refeitos na rodada B, a política `hint`, no lugar dos originais) e grava
`analise_b.json` na pasta do B, com:

- acurácia final de A e de B (Wilson 95%) por modelo, paradigma, idioma e suas
  combinações, nas perguntas com gabarito;
- McNemar exato A × B, pareado pelo mesmo teste (pergunta, paradigma, idioma,
  modelo e repetição): geral, por modelo, por paradigma e por idioma, com
  Bonferroni sobre essas comparações;
- os testes refeitos: quantos o modelo perguntou de novo (e recebeu a dica),
  como terminaram e quantos passaram a acertar; custo da rodada B.

Só a biblioteca padrão do Python.
"""

import csv
import json
import math
import sys
from collections import Counter, defaultdict
from itertools import combinations
from pathlib import Path

HERE = Path(__file__).resolve().parent
MODELS = {
    "0a5dd98f-a683-424c-8e8a-518bcfe372b0": "Opus 5.5",
    "a4ff98fa-fa98-4597-9229-f65376512579": "Haiku 5.5",
    "6607235f-d58a-4eb9-9c67-05133ae6cc9d": "GPT 6.2 sol",
    "1a162972-12e2-4d93-9541-302da24b5f76": "GPT 6 luna",
}
PARADIGMS = ["postgres", "mongodb", "redis"]
LANGS = ["pt", "en"]


def wilson(k: int, n: int, z: float = 1.96):
    if n == 0:
        return (None, None, None)
    p = k / n
    den = 1 + z * z / n
    centre = (p + z * z / (2 * n)) / den
    half = z * math.sqrt(p * (1 - p) / n + z * z / (4 * n * n)) / den
    return (round(p, 4), round(max(0.0, centre - half), 4), round(min(1.0, centre + half), 4))


def binom_two_sided(b: int, c: int) -> float:
    """McNemar exato: P(X <= min(b, c)) * 2 com X ~ Bin(b + c, 0,5)."""
    n = b + c
    if n == 0:
        return 1.0
    k = min(b, c)
    tail = sum(math.comb(n, i) for i in range(k + 1)) / 2**n
    return min(1.0, 2 * tail)


def mcnemar(pairs):
    """pairs: lista de (acerto_a, acerto_b). b = só A acertou; c = só B."""
    b = sum(1 for a, x in pairs if a and not x)
    c = sum(1 for a, x in pairs if x and not a)
    both = sum(1 for a, x in pairs if a and x)
    none = sum(1 for a, x in pairs if not a and not x)
    acc_a = sum(a for a, _ in pairs) / len(pairs)
    acc_b = sum(x for _, x in pairs) / len(pairs)
    return {
        "pairs": len(pairs), "both": both, "only_a": b, "only_b": c, "neither": none,
        "acc_a": round(acc_a, 4), "acc_b": round(acc_b, 4),
        "diff_pp": round((acc_a - acc_b) * 100, 2), "p": binom_two_sided(b, c),
    }


def bonferroni(tests):
    m = len(tests)
    for test in tests:
        test["p_bonferroni"] = min(1.0, test["p"] * m)
        test["significant_5pct"] = test["p_bonferroni"] < 0.05
    return tests


def unit_key(row):
    """A chave do teste, a mesma do executor (`Unit::key`)."""
    return f"{row['question_id']}|{row['paradigm']}|{row['language']}|{row['model']}|r{row['repetition']}"


def scenario_b(run_a: Path, run_b: Path) -> None:
    """O cenário B: A com os testes refeitos em B no lugar dos originais."""
    rows_a = list(csv.DictReader((run_a / "results.csv").open()))
    rows_b = list(csv.DictReader((run_b / "results.csv").open()))
    manifest_a = json.loads((run_a / "manifest.json").read_text())
    manifest_b = json.loads((run_b / "manifest.json").read_text())
    warnings = []
    if manifest_b.get("redoOf") != manifest_a.get("runId"):
        warnings.append(f"a rodada B diz refazer {manifest_b.get('redoOf')!r}, não {manifest_a.get('runId')!r}")
    if manifest_b.get("askUser") != "hint":
        warnings.append(f"a rodada B usou a política {manifest_b.get('askUser')!r}, não 'hint'")
    if manifest_b.get("questionsSha256") != manifest_a.get("questionsSha256"):
        warnings.append("as rodadas usaram conjuntos de perguntas diferentes")

    def prepare(row):
        row["model_name"] = MODELS.get(row["model"], row["model"])
        row["final"] = row["correct_final"] == "1"
        row["first"] = row["correct_first"] == "1"
        row["asked"] = row["asked_user"] == "1"
        return row

    a = {unit_key(r): prepare(r) for r in rows_a}
    b = {unit_key(r): prepare(r) for r in rows_b}
    unknown = sorted(set(b) - set(a))
    if unknown:
        raise SystemExit(f"{len(unknown)} teste(s) da rodada B não existem na A (ex.: {unknown[0]})")
    planned = set(manifest_b.get("order", []))
    missing = sorted(planned - set(b))
    if missing:
        warnings.append(f"{len(missing)} teste(s) do plano da rodada B ainda não rodaram: ficam com o resultado da A")
    failed = sorted(k for k, r in b.items() if r["status"] == "failed")
    if failed:
        warnings.append(f"{len(failed)} teste(s) refeitos terminaram em failed (erro de infraestrutura; refaça com resume --redo-failed)")

    # Só as perguntas com gabarito; o cenário B troca os testes refeitos
    keys = sorted(k for k, r in a.items() if r["unanswerable"] == "0")
    redone = [k for k in keys if k in b]
    merged = {k: (b[k] if k in b else a[k]) for k in keys}
    models = [m for m in MODELS.values() if any(a[k]["model_name"] == m for k in keys)]
    models += sorted({a[k]["model_name"] for k in keys} - set(models))
    paradigms = [p for p in PARADIGMS if any(a[k]["paradigm"] == p for k in keys)]
    paradigms += sorted({a[k]["paradigm"] for k in keys} - set(paradigms))
    langs = [l for l in LANGS if any(a[k]["language"] == l for k in keys)]

    def accuracy(group_keys):
        groups = defaultdict(list)
        for k in keys:
            groups[tuple(a[k][g] if g != "model" else a[k]["model_name"] for g in group_keys)].append(k)
        table = []
        for group, items in sorted(groups.items()):
            n = len(items)
            hits_a = sum(a[k]["final"] for k in items)
            hits_b = sum(merged[k]["final"] for k in items)
            table.append({
                **dict(zip(group_keys, group)), "n": n,
                "redone": sum(1 for k in items if k in b),
                "a": wilson(hits_a, n), "b": wilson(hits_b, n),
                "a_first": wilson(sum(a[k]["first"] for k in items), n),
                "b_first": wilson(sum(merged[k]["first"] for k in items), n),
                "diff_pp": round((hits_b - hits_a) / n * 100, 2),
            })
        return table

    out = {
        "run_a": manifest_a.get("runId"), "run_b": manifest_b.get("runId"),
        "policy_b": manifest_b.get("askUser"),
        "hints_version": manifest_b.get("hintsVersion"), "hints_sha256": manifest_b.get("hintsSha256"),
        "answerable_tests": len(keys), "redone_tests": len(redone),
        "planned_in_b": len(planned), "missing_in_b": len(missing), "failed_in_b": len(failed),
        "warnings": warnings,
    }
    out["accuracy"] = {
        "overall": accuracy([]),
        "model": accuracy(["model"]),
        "paradigm": accuracy(["paradigm"]),
        "language": accuracy(["language"]),
        "paradigm_model": accuracy(["paradigm", "model"]),
        "paradigm_language": accuracy(["paradigm", "language"]),
        "model_language": accuracy(["model", "language"]),
        "paradigm_model_language": accuracy(["paradigm", "model", "language"]),
    }

    # McNemar A × B, pareado pelo mesmo teste; "só A" / "só B" = acertou só num
    def pairs(keep):
        return [(a[k]["final"], merged[k]["final"]) for k in keys if keep(a[k])]

    tests = [{"comparison": "A × B (todos)", **mcnemar(pairs(lambda r: True))}]
    tests += [{"comparison": f"A × B ({m})", **mcnemar(pairs(lambda r, m=m: r["model_name"] == m))} for m in models]
    tests += [{"comparison": f"A × B ({p})", **mcnemar(pairs(lambda r, p=p: r["paradigm"] == p))} for p in paradigms]
    tests += [{"comparison": f"A × B ({l})", **mcnemar(pairs(lambda r, l=l: r["language"] == l))} for l in langs]
    for test in tests:
        # `diff_pp` do mcnemar é A − B; aqui o ganho do cenário B fica explícito
        test["b_minus_a_pp"] = -test["diff_pp"]
    out["mcnemar_a_b"] = bonferroni(tests)

    # Os testes refeitos: o modelo perguntou de novo? como terminou?
    def redone_summary(items):
        n = len(items)
        return {
            "n": n,
            "asked_again": wilson(sum(b[k]["asked"] for k in items), n),
            "correct": wilson(sum(b[k]["final"] for k in items), n),
            "correct_when_asked": wilson(sum(b[k]["final"] for k in items if b[k]["asked"]),
                                         sum(1 for k in items if b[k]["asked"])),
            "correct_without_asking": wilson(sum(b[k]["final"] for k in items if not b[k]["asked"]),
                                             sum(1 for k in items if not b[k]["asked"])),
            "status": dict(Counter(b[k]["status"] for k in items).most_common()),
        }

    out["redone"] = {
        "overall": redone_summary(redone),
        "model": {m: redone_summary([k for k in redone if b[k]["model_name"] == m]) for m in models},
        "paradigm": {p: redone_summary([k for k in redone if b[k]["paradigm"] == p]) for p in paradigms},
        "language": {l: redone_summary([k for k in redone if b[k]["language"] == l]) for l in langs},
        "paradigm_model": {f"{p} / {m}": redone_summary(items) for p in paradigms for m in models
                           for items in [[k for k in redone if b[k]["paradigm"] == p and b[k]["model_name"] == m]] if items},
    }
    # A taxa de pergunta ao usuário nas perguntas com gabarito, A × cenário B
    out["asked_user_rate"] = {
        m: {"a": wilson(sum(a[k]["asked"] for k in keys if a[k]["model_name"] == m),
                        sum(1 for k in keys if a[k]["model_name"] == m)),
            "b": wilson(sum(merged[k]["asked"] for k in keys if a[k]["model_name"] == m),
                        sum(1 for k in keys if a[k]["model_name"] == m))}
        for m in models
    }
    out["cost_usd_b"] = {m: round(sum(float(r["cost_usd"] or 0) for r in rows_b if r["model_name"] == m), 4) for m in models}
    out["cost_usd_b"]["total"] = round(sum(float(r["cost_usd"] or 0) for r in rows_b), 4)

    (run_b / "analise_b.json").write_text(json.dumps(out, ensure_ascii=False, indent=1))
    for warning in warnings:
        print(f"aviso: {warning}")
    overall = out["accuracy"]["overall"][0]
    print(f"cenário B: {len(redone)} teste(s) refeitos de {len(keys)} com gabarito; "
          f"acurácia A {overall['a'][0]:.1%} → B {overall['b'][0]:.1%}")
    print(f"analise_b.json gravado em {run_b}")


def main() -> None:
    args = sys.argv[1:]
    if "--cenario-b" in args:
        at = args.index("--cenario-b")
        if at + 1 >= len(args) or len(args) != 3:
            raise SystemExit("uso: analisar.py PASTA_A --cenario-b PASTA_B")
        run_b = Path(args[at + 1])
        run_a = Path(next(arg for i, arg in enumerate(args) if i not in (at, at + 1)))
        scenario_b(run_a, run_b)
        return
    run = Path(args[0])
    rows = list(csv.DictReader((run / "results.csv").open()))
    category = {}
    for row in csv.DictReader((HERE / "perguntas-todas.csv").open()):
        category["bird_" + row["fonte"].split(":")[1]] = row["categoria"]
    for row in rows:
        row["model_name"] = MODELS.get(row["model"], row["model"])
        row["final"] = row["correct_final"] == "1"
        row["first"] = row["correct_first"] == "1"
        row["category"] = category.get(row["question_id"], "")
        row["dataset"] = row["question_id"]
    answerable = [row for row in rows if row["unanswerable"] == "0"]
    unanswerable = [row for row in rows if row["unanswerable"] == "1"]
    out = {"run": run.name, "tests": len(rows), "answerable_tests": len(answerable),
           "unanswerable_tests": len(unanswerable)}

    def accuracy(group_keys, data=answerable):
        groups = defaultdict(list)
        for row in data:
            groups[tuple(row[key] for key in group_keys)].append(row)
        table = []
        for key, items in sorted(groups.items()):
            n = len(items)
            table.append({
                **dict(zip(group_keys, key)), "n": n,
                "final": wilson(sum(r["final"] for r in items), n),
                "first": wilson(sum(r["first"] for r in items), n),
            })
        return table

    out["accuracy"] = {
        "overall": accuracy([]),
        "paradigm": accuracy(["paradigm"]),
        "model": accuracy(["model_name"]),
        "language": accuracy(["language"]),
        "paradigm_model": accuracy(["paradigm", "model_name"]),
        "paradigm_language": accuracy(["paradigm", "language"]),
        "model_language": accuracy(["model_name", "language"]),
        "paradigm_model_language": accuracy(["paradigm", "model_name", "language"]),
        "difficulty": accuracy(["difficulty"]),
        "paradigm_difficulty": accuracy(["paradigm", "difficulty"]),
        "category": accuracy(["category"]),
        "paradigm_category": accuracy(["paradigm", "category"]),
    }

    # Unidade pareada: tudo menos o fator comparado
    index = {(r["question_id"], r["paradigm"], r["model_name"], r["language"]): r["final"] for r in answerable}
    questions = sorted({r["question_id"] for r in answerable})
    names = list(MODELS.values())

    def lang_pairs(models, paradigms):
        return [(index[(q, p, m, "pt")], index[(q, p, m, "en")])
                for q in questions for p in paradigms for m in models]

    language = [{"comparison": "PT × EN (todos)", **mcnemar(lang_pairs(names, PARADIGMS))}]
    language += [{"comparison": f"PT × EN ({m})", **mcnemar(lang_pairs([m], PARADIGMS))} for m in names]
    language += [{"comparison": f"PT × EN ({p})", **mcnemar(lang_pairs(names, [p]))} for p in PARADIGMS]
    out["mcnemar_language"] = bonferroni(language)

    models = []
    for a, b in combinations(names, 2):
        pairs = [(index[(q, p, a, l)], index[(q, p, b, l)]) for q in questions for p in PARADIGMS for l in LANGS]
        models.append({"comparison": f"{a} × {b}", **mcnemar(pairs)})
    out["mcnemar_models"] = bonferroni(models)

    paradigms = []
    for a, b in combinations(PARADIGMS, 2):
        pairs = [(index[(q, a, m, l)], index[(q, b, m, l)]) for q in questions for m in names for l in LANGS]
        paradigms.append({"comparison": f"{a} × {b}", **mcnemar(pairs)})
    out["mcnemar_paradigms"] = bonferroni(paradigms)

    # Topo × pequeno, dentro de cada provedor
    tiers = []
    for top, small in [("Opus 5.5", "Haiku 5.5"), ("GPT 6.2 sol", "GPT 6 luna")]:
        pairs = [(index[(q, p, top, l)], index[(q, p, small, l)]) for q in questions for p in PARADIGMS for l in LANGS]
        tiers.append({"comparison": f"{top} × {small}", **mcnemar(pairs)})
    out["mcnemar_tiers"] = bonferroni(tiers)

    # Correção automática: quanto a acurácia sobe da 1ª tentativa ao fim
    out["self_correction"] = [
        {"paradigm": p, "model": m,
         "first": round(sum(r["first"] for r in items) / len(items), 4),
         "final": round(sum(r["final"] for r in items) / len(items), 4),
         "recovered": sum(1 for r in items if r["final"] and not r["first"])}
        for p in PARADIGMS for m in names
        for items in [[r for r in answerable if r["paradigm"] == p and r["model_name"] == m]]
    ]

    # Sem resposta possível
    def refusals(items):
        status = Counter(r["status"] for r in items)
        return {"n": len(items), "clarification": status["clarification"], "replied": status["replied"],
                "answered": status["answered"], "other": len(items) - status["clarification"] - status["replied"] - status["answered"],
                "strict": wilson(status["clarification"], len(items)),
                "no_invention": wilson(status["clarification"] + status["replied"], len(items))}

    out["unanswerable"] = {
        "overall": refusals(unanswerable),
        "model": {m: refusals([r for r in unanswerable if r["model_name"] == m]) for m in names},
        "paradigm": {p: refusals([r for r in unanswerable if r["paradigm"] == p]) for p in PARADIGMS},
        "language": {l: refusals([r for r in unanswerable if r["language"] == l]) for l in LANGS},
    }

    # Erros das perguntas com gabarito
    wrong = [r for r in answerable if not r["final"]]
    out["errors"] = {
        "status": dict(Counter(r["status"] for r in wrong)),
        "mismatch_by_paradigm": {p: dict(Counter(r["mismatch"] or "(sem resultado)" for r in wrong if r["paradigm"] == p)) for p in PARADIGMS},
        "final_kind_by_paradigm": {p: dict(Counter(r["final_kind"] or "(nenhum)" for r in wrong if r["paradigm"] == p)) for p in PARADIGMS},
        "failure_class": dict(Counter(r["first_failure_class"] for r in answerable if r["first_failure_class"])),
        "failure_stage": dict(Counter(r["first_failed_stage"] for r in answerable if r["first_failed_stage"])),
        "asked_user": dict(Counter((r["paradigm"], r["model_name"]) for r in rows if r["asked_user"] == "1").most_common()),
        "invalid_outputs": sum(int(r["invalid_outputs"]) for r in rows),
        "invalid_queries": sum(int(r["invalid_queries"]) for r in rows),
        "query_attempts": sum(int(r["query_attempts"]) for r in rows),
    }
    out["errors"]["asked_user"] = {f"{p} / {m}": n for (p, m), n in out["errors"]["asked_user"].items()}

    def median(values):
        values = sorted(values)
        mid = len(values) // 2
        return values[mid] if len(values) % 2 else (values[mid - 1] + values[mid]) / 2

    out["time_ms"] = {
        f"{p} / {m}": {"median": median([int(r["turn_ms"]) for r in rows if r["paradigm"] == p and r["model_name"] == m]),
                       "mean": round(sum(int(r["turn_ms"]) for r in rows if r["paradigm"] == p and r["model_name"] == m) / 444)}
        for p in PARADIGMS for m in names
    }
    out["time_ms_paradigm"] = {p: median([int(r["turn_ms"]) for r in rows if r["paradigm"] == p]) for p in PARADIGMS}
    out["cost_usd"] = {m: round(sum(float(r["cost_usd"]) for r in rows if r["model_name"] == m), 2) for m in names}
    out["cost_usd"]["total"] = round(sum(float(r["cost_usd"]) for r in rows), 2)
    out["tokens"] = {m: {"input": sum(int(r["input_tokens"]) for r in rows if r["model_name"] == m),
                         "output": sum(int(r["output_tokens"]) for r in rows if r["model_name"] == m)} for m in names}
    out["exact_match_postgres"] = {
        "tests": sum(1 for r in answerable if r["paradigm"] == "postgres" and r["exact_match"] != ""),
        "matches": sum(1 for r in answerable if r["paradigm"] == "postgres" and r["exact_match"] == "1"),
    }

    (run / "analise.json").write_text(json.dumps(out, ensure_ascii=False, indent=1))
    print(f"analise.json gravado em {run}")


if __name__ == "__main__":
    main()
