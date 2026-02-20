# Tutorial : Implémenter un nouveau domaine d'optimisation

Ce guide explique pas-à-pas comment créer un nouveau domaine d'optimisation en s'appuyant sur `optimization-framework`. L'implémentation SQL existante (`crates/sql-optimizer`) sert de référence concrète tout au long du tutoriel.

## Concepts clés

Le framework modélise toute optimisation itérative comme :

1. Un **domaine** qui sait évaluer et générer des candidats
2. Un **moteur** (`OptimizationEngine`) qui orchestre la boucle d'optimisation
3. Des **sessions** qui persistent l'état entre les rounds
4. Une **stratégie de phases** qui oriente les générations au fil du temps

Le contrat entre le framework et ton domaine est défini par le trait `Domain` et ses **5 types associés**.

## Étape 1 : Définir les types associés

Chaque domaine doit fournir 5 types. Voici ce qu'ils représentent, avec l'équivalent SQL comme exemple :

```rust
use optimization_framework::{Domain, EvalResult, RoundContext};

#[async_trait]
impl Domain for MonDomaine {
    /// Configuration de la session. Chargée au démarrage, immutable pendant l'optimisation.
    /// SQL: SqlConfig { query, database_url, max_rounds, warmup_runs, ... }
    type Config = MaConfig;

    /// État persisté entre les rounds. Mutable — le domaine peut l'enrichir au fil du temps.
    /// SQL: SqlState { schema, baseline_targets }
    type State = MonState;

    /// Un candidat proposé par le générateur. C'est ce qu'on va évaluer.
    /// SQL: LlmCandidate { name, sql, indexes, analysis, optimization_type }
    type Candidate = MonCandidat;

    /// Métriques de benchmark. Résultat de l'évaluation d'un candidat.
    /// SQL: SqlMetrics { average_time_ms, min_time_ms, max_time_ms, execution_plan, rows_returned }
    type Metrics = MesMetriques;

    /// Phases d'optimisation. Enum ordonnée — le moteur passe d'une phase à la suivante
    /// quand il stagne. Permet de varier la stratégie de génération.
    /// SQL: SqlPhase { IndexFocused, QueryRewrite, Combined, Aggressive }
    type Phase = MaPhase;

    // ... méthodes (voir étapes suivantes)
}
```

**Contraintes sur les types :** Tous doivent implémenter `Clone + Serialize + DeserializeOwned + Send + Sync + Debug`. `State` doit aussi implémenter `Default` (état initial vide). `Phase` doit implémenter `PartialEq` (pour détecter les transitions).

## Étape 2 : Implémenter `initialize`

Appelée une seule fois au démarrage de la session. Elle doit :
- Préparer l'état initial du domaine (collecte d'infos, setup, etc.)
- Calculer le **baseline** (évaluation de référence, sans optimisation)

```rust
async fn initialize(&self, config: &MaConfig)
    -> Result<(MonState, EvalResult<MesMetriques>)>
{
    // 1. Construire l'état initial
    let state = MonState {
        context_data: collect_context(config).await?,
        ..Default::default()
    };

    // 2. Évaluer le baseline
    let baseline = EvalResult {
        id: 0,
        name: "Baseline".into(),
        analysis: "Évaluation initiale sans modification".into(),
        metrics: Some(run_benchmark(config).await?),
        is_valid: true,
        failure_reason: FailureReason::None,
        improvement_pct: None,
        category: None,
    };

    Ok((state, baseline))
}
```

**Référence SQL** : `SqlDomain::initialize()` collecte le schéma enrichi (colonnes, index, FK) puis exécute le benchmark baseline dans une transaction rollback. Voir `crates/sql-optimizer/src/domain.rs:47`.

## Étape 3 : Implémenter `generate_candidates`

Appelée à chaque round. Reçoit un `RoundContext` riche en informations pour guider la génération.

```rust
async fn generate_candidates(&self, ctx: &RoundContext<'_, Self>)
    -> Result<Vec<MonCandidat>>
{
    // ctx.config       — la configuration de la session
    // ctx.state        — l'état courant du domaine
    // ctx.current_best — le meilleur résultat à ce jour (EvalResult)
    // ctx.history      — l'historique des tentatives passées
    // ctx.strategy     — la stratégie courante (phase actuelle, stagnation)
    // ctx.previous_attempts — tous les EvalResult passés
    // ctx.round        — numéro du round

    // Utiliser ctx.strategy.phase pour adapter la génération
    let guidance = match &ctx.strategy.phase {
        MaPhase::Exploration => "Explore broadly",
        MaPhase::Exploitation => "Focus on what worked",
        MaPhase::FinalTuning => "Fine-tune the best approach",
    };

    // Utiliser l'historique pour éviter de répéter les échecs
    let history_context = ctx.history.to_context_string();
    // -> "SUCCESSFUL STRATEGIES:\n  - RewriteJoin: avg 12.3% improvement\n..."
    // -> "AVOID (repeatedly failed):\n  - AddIndex: failed 4 times\n..."

    // Vérifier si une catégorie a trop échoué
    if ctx.history.should_skip("some_category") {
        // ne pas générer de candidat de cette catégorie
    }

    generate_with_llm(ctx.config, guidance, &history_context).await
}
```

**Référence SQL** : `SqlDomain::generate_candidates()` construit un prompt LLM avec le schéma, le plan d'exécution du meilleur candidat, l'historique, et des directives de phase. Voir `crates/sql-optimizer/src/domain.rs:69`.

## Étape 4 : Implémenter `evaluate`

Évalue un seul candidat. Doit retourner un `EvalResult<Metrics>` complet.

```rust
async fn evaluate(
    &self,
    config: &MaConfig,
    state: &MonState,
    candidate: &MonCandidat,
    baseline_metric: f64,  // métrique primaire du meilleur résultat actuel
    attempt_id: usize,
) -> Result<EvalResult<MesMetriques>>
{
    let mut result = EvalResult {
        id: attempt_id,
        name: candidate.name.clone(),
        analysis: candidate.description.clone(),
        metrics: None,
        is_valid: false,
        failure_reason: FailureReason::None,
        improvement_pct: None,
        category: Some(candidate.category.clone()), // pour l'historique
    };

    // 1. Valider le candidat
    if let Err(e) = validate(candidate) {
        result.failure_reason = FailureReason::Syntax(e.to_string());
        return Ok(result);  // On retourne Ok, pas Err — l'échec est dans le result
    }

    // 2. Vérifier la correction sémantique (si applicable)
    if !check_correctness(config, candidate).await {
        result.failure_reason = FailureReason::Logic("Résultat différent".into());
        return Ok(result);
    }

    // 3. Mesurer les métriques
    let metrics = benchmark(config, candidate).await?;
    let candidate_metric = metrics.primary_value;
    let improvement = (baseline_metric - candidate_metric) / baseline_metric * 100.0;

    result.metrics = Some(metrics);
    result.improvement_pct = Some(improvement);
    result.is_valid = true;

    Ok(result)
}
```

**Points importants :**
- **Retourner `Ok(result)` même en cas d'échec** — le framework gère les échecs via `result.is_valid` et `result.failure_reason`. Réserver `Err(...)` pour les erreurs infra (réseau, I/O).
- **`FailureReason`** a 5 variantes : `None`, `Syntax(String)`, `Logic(String)`, `Runtime(String)`, `DomainSpecific(String)`, `Timeout`.
- **`category`** est un `Option<String>` utilisé par l'historique. Convertir tes enums en String.

**Référence SQL** : `benchmark_candidate()` crée des index dans une transaction, vérifie le checksum des résultats, fait des warmup runs puis des measurement runs, et rollback la transaction. Voir `crates/sql-optimizer/src/benchmark.rs:48`.

## Étape 5 : Implémenter les méthodes de configuration

```rust
/// Métrique primaire — plus petit = meilleur.
/// C'est cette valeur que le moteur compare pour trouver le "best".
fn primary_metric(metrics: &MesMetriques) -> f64 {
    metrics.primary_value  // ex: temps d'exécution en ms
}

/// Phase initiale.
fn initial_phase(&self) -> MaPhase {
    MaPhase::Exploration
}

/// Phase suivante. Retourner None à la dernière phase pour signaler la fin.
fn next_phase(&self, current: &MaPhase) -> Option<MaPhase> {
    match current {
        MaPhase::Exploration => Some(MaPhase::Exploitation),
        MaPhase::Exploitation => Some(MaPhase::FinalTuning),
        MaPhase::FinalTuning => None,
    }
}

/// Nombre max de rounds (typiquement depuis la config).
fn max_rounds(&self, config: &MaConfig) -> usize {
    config.max_rounds
}

/// Seuil minimum d'amélioration (%) pour accepter un candidat comme "meilleur".
/// Évite les faux positifs dûs au bruit de mesure.
fn min_improvement_threshold(&self, config: &MaConfig) -> f64 {
    config.min_threshold  // ex: 2.0 (%)
}

/// Extrait le nom et la catégorie d'un candidat pour l'historique.
/// La catégorie est optionnelle — si None, pas d'enregistrement dans l'historique.
fn candidate_info(candidate: &MonCandidat) -> (String, Option<String>) {
    (candidate.name.clone(), Some(candidate.category.clone()))
}
```

**Méthodes avec defaults (overridables) :**
- `generation_retries() -> usize { 3 }` — nombre de retries si `generate_candidates` échoue ou retourne vide
- `phase_transition_threshold() -> usize { 2 }` — nombre de rounds sans amélioration avant de changer de phase

## Étape 6 : Implémenter `generate_report`

Appelée en fin de session pour produire un rapport lisible.

```rust
fn generate_report(
    &self,
    config: &MaConfig,
    state: &MonState,
    baseline: &EvalResult<MesMetriques>,
    best: &EvalResult<MesMetriques>,
    attempts: &[EvalResult<MesMetriques>],
) -> Result<String> {
    let mut report = String::new();
    report.push_str("# Optimization Report\n\n");

    let baseline_metric = Self::primary_metric(baseline.metrics.as_ref().unwrap());
    let best_metric = Self::primary_metric(best.metrics.as_ref().unwrap());
    let improvement = (baseline_metric - best_metric) / baseline_metric * 100.0;

    report.push_str(&format!("Baseline: {:.2}\n", baseline_metric));
    report.push_str(&format!("Best: {:.2} ({:+.1}%)\n", best_metric, improvement));
    report.push_str(&format!("Candidates tested: {}\n\n", attempts.len()));

    for attempt in attempts {
        report.push_str(&format!(
            "- {} | valid={} | improvement={:+.1}%\n",
            attempt.name,
            attempt.is_valid,
            attempt.improvement_pct.unwrap_or(0.0)
        ));
    }

    Ok(report)
}
```

## Étape 7 : Câbler et lancer

```rust
use optimization_framework::{OptimizationEngine, InMemorySessionStore, ProgressCallback};
use std::sync::Arc;

// 1. Créer le domaine
let domain = MonDomaine::new(/* dépendances */);

// 2. Créer le store de sessions (in-memory ou custom)
let store = InMemorySessionStore::new();

// 3. Créer le moteur
let engine = OptimizationEngine::new(domain, store);

// 4. Démarrer une session (initialize + baseline)
let config = MaConfig { /* ... */ };
let session_id = engine.start(config, None).await?;

// 5. Lancer l'optimisation complète
let result = engine.run_to_completion(&session_id, None, None).await?;
// result.improvement_pct => amélioration globale en %
// result.total_candidates => nombre de candidats testés

// 6. Générer le rapport
let report = engine.generate_report(&session_id).await?;
```

**Variantes :**

```rust
// Round par round (pour du contrôle fin ou une UI)
loop {
    let round = engine.run_round(&session_id, None).await?;
    if round.finished { break; }
}

// Avec progress callback
let progress: Arc<dyn ProgressCallback<MonDomaine>> = Arc::new(MonProgress);
engine.start(config, Some(progress.clone())).await?;
engine.run_to_completion(&session_id, Some(progress), None).await?;

// Avec cancellation (ex: depuis un endpoint HTTP)
use tokio_util::sync::CancellationToken;
let token = CancellationToken::new();
let cancel = token.clone();
tokio::spawn(async move {
    tokio::time::sleep(Duration::from_secs(300)).await;
    cancel.cancel();  // timeout de 5 minutes
});
engine.run_to_completion(&session_id, None, Some(token)).await?;

// Contrôle de session
engine.pause(&session_id).await?;
engine.resume(&session_id).await?;
engine.cancel(&session_id).await?;

// Accès partagé (pour du web / multi-thread)
let engine = OptimizationEngine::with_shared(Arc::new(domain), Arc::new(store));
```

## Étape 8 (optionnel) : Progress Callback

Pour recevoir les événements en temps réel :

```rust
use optimization_framework::ProgressCallback;

struct MonProgress;

impl ProgressCallback<MonDomaine> for MonProgress {
    fn on_round_start(&self, round: usize, total: usize) {
        println!("Round {}/{}", round, total);
    }

    fn on_candidate_evaluated(&self, result: &EvalResult<MesMetriques>) {
        if result.is_valid {
            println!("  {} : {:+.1}%", result.name, result.improvement_pct.unwrap_or(0.0));
        } else {
            println!("  {} : FAILED — {}", result.name, result.failure_reason);
        }
    }

    fn on_round_complete(&self, round: usize, best: &EvalResult<MesMetriques>) {
        println!("Round {} done. Best: {}", round, best.name);
    }

    fn on_phase_transition(&self, new_phase: &MaPhase) {
        println!("Phase -> {:?}", new_phase);
    }

    fn on_complete(&self, result: &EngineResult<MonDomaine>) {
        println!("Terminé ! {:+.1}% d'amélioration", result.improvement_pct);
    }
}
```

## Étape 9 (optionnel) : SessionStore custom

Pour persister les sessions en base de données :

```rust
use optimization_framework::{SessionStore, Session, SessionId};

struct PostgresSessionStore { pool: PgPool }

#[async_trait]
impl SessionStore<MonDomaine> for PostgresSessionStore {
    async fn create(&self, session: Session<MonDomaine>) -> Result<SessionId> {
        let json = serde_json::to_value(&session)?;
        sqlx::query("INSERT INTO sessions (id, data) VALUES ($1, $2)")
            .bind(&session.id)
            .bind(&json)
            .execute(&self.pool).await?;
        Ok(session.id)
    }

    async fn get(&self, id: &SessionId) -> Result<Option<Session<MonDomaine>>> {
        // SELECT data FROM sessions WHERE id = $1
        // serde_json::from_value(row.data)
        todo!()
    }

    async fn update(&self, id: &SessionId, session: Session<MonDomaine>) -> Result<()> {
        // UPDATE sessions SET data = $2 WHERE id = $1
        todo!()
    }

    async fn delete(&self, id: &SessionId) -> Result<()> {
        // DELETE FROM sessions WHERE id = $1
        todo!()
    }

    async fn list(&self) -> Result<Vec<SessionId>> {
        // SELECT id FROM sessions
        todo!()
    }
}
```

Tous les types de session sont `Serialize + DeserializeOwned`, donc le passage par JSON fonctionne directement.

## Récapitulatif : ce que le moteur fait pour toi

| Responsabilité | Framework | Domaine |
|---|---|---|
| Boucle d'optimisation | `engine.rs` | — |
| Gestion des sessions | `session/` | — |
| Transitions de phase | `strategy.rs` | `next_phase()` |
| Historique des tentatives | `history.rs` | `candidate_info()` |
| Comparaison des candidats | `engine.rs` via `primary_metric()` | `primary_metric()` |
| Retries sur génération | `engine.rs` | `generation_retries()` |
| Cancellation / Pause / Resume | `engine.rs` | — |
| Initialisation + baseline | — | `initialize()` |
| Génération de candidats | — | `generate_candidates()` |
| Évaluation / benchmark | — | `evaluate()` |
| Rapport final | — | `generate_report()` |

## Pièges courants

1. **`evaluate` doit retourner `Ok(result)` même si le candidat échoue.** Mettre l'échec dans `result.failure_reason`, pas dans `Err(...)`. Le moteur n'attrape pas les erreurs de candidats — un `Err` arrête la session entière.

2. **`primary_metric` : plus petit = meilleur.** Le moteur considère qu'un candidat est meilleur si `primary_metric(candidat) < primary_metric(best)`. Si ta métrique est un score (plus grand = meilleur), retourne le négatif ou l'inverse.

3. **`State::default()` doit être un état vide valide.** Il est utilisé avant que `initialize` ne remplisse l'état réel.

4. **`category` dans `EvalResult` et `candidate_info` doit être cohérent.** C'est un `String` — le framework ne connaît pas tes enums. Utilise `to_string()` ou un mapping fixe.

5. **Les sessions sont clonées à chaque lecture/écriture.** Si tes types sont lourds (gros vecteurs, images), considère `Arc` ou lazy loading dans le `State`.

6. **La transition de phase se fait après N rounds sans amélioration**, pas N rounds total. Si un round génère 0 candidats (retries épuisés), ça compte comme un round sans amélioration.

## Fichiers de référence

| Fichier | Rôle |
|---|---|
| `crates/optimization-framework/src/domain.rs` | Trait `Domain` — le contrat à implémenter |
| `crates/optimization-framework/src/engine.rs` | Boucle d'optimisation — pour comprendre le flux |
| `crates/optimization-framework/src/types.rs` | `EvalResult<M>`, `FailureReason` |
| `crates/optimization-framework/src/strategy.rs` | Logique de transition de phase |
| `crates/optimization-framework/src/history.rs` | `OptimizationHistory` — API pour l'historique |
| `crates/optimization-framework/src/session/mod.rs` | `Session<D>`, `OptimizationState<D>` |
| `crates/sql-optimizer/src/domain.rs` | **Implémentation de référence** — `SqlDomain` |
| `crates/sql-optimizer/src/benchmark.rs` | Exemple concret de `evaluate()` |
| `crates/sql-optimizer/src/config.rs` | Exemple de `Config` avec `Default` et chargement YAML |
| `crates/sql-optimizer/src/types.rs` | Exemples de `Metrics`, `Phase`, `State`, `Candidate` |
