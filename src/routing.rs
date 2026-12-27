use super::*;

const MAX_AUDIT_CANDIDATES: usize = 16;
#[derive(Clone, Copy, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum Eligibility {
    Eligible,
    AliasDisabled,
    CredentialRoute,
    CloudNotAllowed,
    AlreadyTried,
    Disabled,
    Context,
    Streaming,
    Capability,
    PhysicalUnavailable,
    CoolingDown,
    Stale,
    Unreachable,
    NotServing,
    StaleHealth,
    StaleQualification,
    Full,
    FallbackGate,
    RaceFull,
}
impl Eligibility {
    fn from_reason(reason: &str) -> Self {
        match reason {
            "alias_disabled" => Self::AliasDisabled,
            "credential_route" => Self::CredentialRoute,
            "cloud_not_allowed" => Self::CloudNotAllowed,
            "already_tried" => Self::AlreadyTried,
            "disabled" => Self::Disabled,
            "context" => Self::Context,
            "streaming" => Self::Streaming,
            "capability" => Self::Capability,
            "physical_unavailable" => Self::PhysicalUnavailable,
            "cooling_down" => Self::CoolingDown,
            "stale" => Self::Stale,
            "unreachable" => Self::Unreachable,
            "stale_health" => Self::StaleHealth,
            "stale_qualification" => Self::StaleQualification,
            "full" => Self::Full,
            _ => Self::NotServing,
        }
    }
}
#[derive(Clone, Copy)]
enum SelectionReason {
    OnlyEligible,
    OccupancyRank,
    AffinityTie,
    AffinityPreferred,
    VelaPreferred,
    PriorityTie,
    RotationTie,
    NoEligible,
    CapacityExhausted,
    CapacityChanged,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SelectionFailure {
    Unavailable,
    Capacity,
    Changed,
    QueueExpired,
    RequestExpired,
}

pub(super) struct SelectedRoute {
    pub idx: usize,
    pub permit: OwnedSemaphorePermit,
    pub reason: &'static str,
    pub fallback_reason: Option<&'static str>,
}

impl SelectionReason {
    fn name(self) -> &'static str {
        match self {
            Self::OnlyEligible => "only_eligible",
            Self::OccupancyRank => "occupancy_rank",
            Self::AffinityTie => "affinity_tie",
            Self::AffinityPreferred => "affinity_preferred",
            Self::VelaPreferred => "vela_preferred",
            Self::PriorityTie => "priority_tie",
            Self::RotationTie => "rotation_tie",
            Self::NoEligible => "no_eligible",
            Self::CapacityExhausted => "capacity_exhausted",
            Self::CapacityChanged => "capacity_changed",
        }
    }
}
#[derive(serde::Serialize)]
struct CandidateSnapshot<'route> {
    #[serde(skip)]
    idx: usize,
    route: &'route str,
    status: &'static str,
    free: usize,
    capacity: usize,
    priority: u32,
    fallback_only: bool,
    preferred: bool,
    eligibility: Eligibility,
}
struct SelectionAudit<'route> {
    candidates: Vec<CandidateSnapshot<'route>>,
    enabled: bool,
    omitted: usize,
}
impl<'route> SelectionAudit<'route> {
    fn new() -> Self {
        Self {
            candidates: Vec::new(),
            enabled: tracing::enabled!(tracing::Level::INFO),
            omitted: 0,
        }
    }
    fn capture(
        &mut self,
        runtime: &'route Runtime,
        idx: usize,
        entry: &config::AliasRoute,
        preferred: Option<usize>,
        eligibility: Eligibility,
    ) {
        if !self.enabled {
            return;
        }
        if self.candidates.len() == MAX_AUDIT_CANDIDATES {
            self.omitted += 1;
            return;
        }
        self.candidates.push(CandidateSnapshot {
            idx,
            route: crate::audit::label(&runtime.policy.routes[idx].config.name),
            status: runtime.observations.lock().unwrap()[idx].status.name(),
            free: runtime.semaphores[idx].available_permits(),
            capacity: runtime.policy.routes[idx].config.safe_concurrency,
            priority: entry.priority,
            fallback_only: entry.fallback_only,
            preferred: preferred == Some(idx),
            eligibility,
        });
    }
    fn update(&mut self, _runtime: &Runtime, idx: usize, eligibility: Eligibility) {
        if let Some(candidate) = self
            .candidates
            .iter_mut()
            .find(|candidate| candidate.idx == idx)
        {
            candidate.eligibility = eligibility;
        }
    }
    fn emit(
        &self,
        runtime: &Runtime,
        alias: &str,
        attempt: usize,
        selected: Option<usize>,
        reason: SelectionReason,
    ) {
        if self.enabled {
            info!(alias=crate::audit::label(alias),attempt,route=selected.map(|idx|crate::audit::label(&runtime.policy.routes[idx].config.name)),reason=reason.name(),candidates=%serde_json::to_string(&self.candidates).expect("bounded diagnostics"),candidates_omitted=self.omitted,policy_generation=runtime.policy_generation,policy_sha256=%runtime.policy_digest,"selection decision");
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MissingCapability {
    Text,
    Image,
    Tools,
    JsonSchema,
    JsonObject,
    Responses,
    ResponsesJsonSchema,
    ResponsesJsonObject,
    Streaming,
}

impl MissingCapability {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Image => "image",
            Self::Tools => "tools",
            Self::JsonSchema => "json_schema",
            Self::JsonObject => "json_object",
            Self::Responses => "responses",
            Self::ResponsesJsonSchema => "responses_json_schema",
            Self::ResponsesJsonObject => "responses_json_object",
            Self::Streaming => "streaming",
        }
    }
}

pub(super) fn missing_capabilities(
    route: &config::Route,
    stream: bool,
    needs: RequestCapabilities,
) -> Vec<MissingCapability> {
    [
        (MissingCapability::Text, true),
        (MissingCapability::Image, needs.image),
        (MissingCapability::Tools, needs.tools),
        (MissingCapability::JsonSchema, needs.json_schema),
        (MissingCapability::JsonObject, needs.json_object),
        (MissingCapability::Responses, needs.responses),
        (
            MissingCapability::ResponsesJsonSchema,
            needs.responses_json_schema,
        ),
        (
            MissingCapability::ResponsesJsonObject,
            needs.responses_json_object,
        ),
        (MissingCapability::Streaming, stream),
    ]
    .into_iter()
    .filter_map(|(capability, required)| {
        let supported = if capability == MissingCapability::Streaming {
            route.streaming
        } else {
            route
                .capabilities
                .iter()
                .any(|name| name == capability.name())
        };
        (required && !supported).then_some(capability)
    })
    .collect()
}

pub(super) fn route_ineligibility(
    runtime: &Runtime,
    route_idx: usize,
    stream: bool,
    required_context: u32,
    needs: RequestCapabilities,
) -> Option<&'static str> {
    let route = &runtime.policy.routes[route_idx].config;
    if !route.enabled {
        return Some("disabled");
    }
    if required_context > route.context_limit {
        return Some("context");
    }
    if stream && !route.streaming {
        return Some("streaming");
    }
    if !missing_capabilities(route, false, needs).is_empty() {
        return Some("capability");
    }
    if runtime.breaker.is_open(route_idx) {
        return Some("cooling_down");
    }
    let observations = runtime.observations.lock().unwrap();
    let obs = &observations[route_idx];
    if !physical_route_ready(runtime, route_idx, &observations) {
        return Some("physical_unavailable");
    }
    if obs.status != RouteStatus::Serving {
        return Some(match obs.status {
            RouteStatus::CoolingDown => "cooling_down",
            RouteStatus::Stale => "stale",
            RouteStatus::Unreachable => "unreachable",
            _ => "not_serving",
        });
    }
    if !obs.checked.is_some_and(|t| {
        t.elapsed() <= Duration::from_secs(runtime.policy.config.refresh_seconds * 3)
    }) {
        return Some("stale_health");
    }
    if !obs
        .qualified
        .is_some_and(|t| t.elapsed() <= status::QUALIFICATION_MAX_AGE)
    {
        return Some("stale_qualification");
    }
    if runtime.semaphores[route_idx].available_permits() == 0 {
        return Some("full");
    }
    None
}

// Inputs remain explicit to preserve the established route-selection call contract.
#[allow(clippy::too_many_arguments)]
/// Cloud routes bill per request and `cloud_allowed` also gates Codex, so a
/// credential must opt in and name the cloud route explicitly. An empty
/// `allowed_routes` list (every route) never reaches a cloud route.
pub(super) fn cloud_route_permitted(
    kind: config::RouteKind,
    cloud_allowed: bool,
    allowed_routes: &[String],
) -> bool {
    kind != config::RouteKind::Cloud || (cloud_allowed && !allowed_routes.is_empty())
}

#[derive(Clone, Copy)]
pub(super) struct RouteSelection<'a> {
    pub(super) alias_name: &'a str,
    pub(super) alias: &'a config::Alias,
    pub(super) stream: bool,
    pub(super) required_context: u32,
    pub(super) needs: RequestCapabilities,
    pub(super) excluded: &'a [usize],
    pub(super) affinity_key: Option<&'a [u8; 32]>,
    pub(super) allowed_routes: &'a [String],
    pub(super) cloud_allowed: bool,
    pub(super) queue_window: Option<(Instant, Duration)>,
    pub(super) request_window: Option<(Instant, Duration)>,
    // Do not alter the endpoint selection behavior of virtual/model policy
    // targets, even if their target happens to be the generated alias.
    pub(super) direct_auto: bool,
}

#[cfg(test)]
pub(super) fn select_route(
    runtime: &Runtime,
    request: RouteSelection<'_>,
) -> std::result::Result<SelectedRoute, SelectionFailure> {
    select_route_preferred(runtime, request, &[])
}

pub(super) fn select_route_preferred(
    runtime: &Runtime,
    request: RouteSelection<'_>,
    advisory_routes: &[usize],
) -> std::result::Result<SelectedRoute, SelectionFailure> {
    let RouteSelection {
        alias_name,
        alias,
        stream,
        required_context,
        needs,
        excluded,
        affinity_key,
        allowed_routes,
        cloud_allowed,
        queue_window,
        request_window,
        direct_auto,
    } = request;
    let auto = direct_auto && runtime.policy.generated_auto_alias.as_deref() == Some(alias_name);
    let state = |idx: usize| {
        if auto && runtime.semaphores[idx].is_closed() {
            Some("not_serving")
        } else {
            route_ineligibility(runtime, idx, stream, required_context, needs)
        }
    };
    // Match forwarding's total-before-queue deadline order. Direct auto
    // must not commit a placement after lock or health-check delay consumes
    // the request budget; other aliases retain their existing queue contract.
    let check_deadlines = || {
        if auto && request_window.is_some_and(|(since, budget)| since.elapsed() >= budget) {
            Err(SelectionFailure::RequestExpired)
        } else if queue_window.is_some_and(|(since, wait)| since.elapsed() >= wait) {
            Err(SelectionFailure::QueueExpired)
        } else {
            Ok(())
        }
    };
    // Serialize the utilization snapshot, tie rotation, and physical admission.
    let mut selection = runtime.selection.lock().unwrap();
    check_deadlines()?;
    let now = Instant::now();
    let lease_duration = Duration::from_secs(runtime.policy.config.affinity_lease_seconds);
    if now.duration_since(selection.last_prune) >= Duration::from_secs(60) {
        let before = selection.leases.len();
        selection
            .leases
            .retain(|_, lease| now.duration_since(lease.last_seen) < lease_duration);
        runtime
            .affinity_expired
            .fetch_add((before - selection.leases.len()) as u64, Ordering::Relaxed);
        selection.last_prune = now;
    }
    let preferred = affinity_key.and_then(|key| {
        let lease = selection.leases.get(key)?;
        if now.duration_since(lease.last_seen) < lease_duration {
            Some(lease.route_idx)
        } else {
            selection.leases.remove(key);
            runtime.affinity_expired.fetch_add(1, Ordering::Relaxed);
            None
        }
    });
    let mut audit = SelectionAudit::new();
    // All authorized auto candidates, including those whose health or
    // physical availability may change during this bounded selection.
    let mut auto_scope = Vec::new();
    let mut candidates: Vec<_> = alias
        .routes
        .iter()
        .filter_map(|entry| {
            let idx = runtime
                .policy
                .routes
                .iter()
                .position(|r| r.config.name == entry.route)?;
            if !entry.enabled {
                audit.capture(runtime, idx, entry, preferred, Eligibility::AliasDisabled);
                record_skip(runtime, alias_name, idx, "alias_disabled");
                return None;
            }
            if !allowed_routes.is_empty() && !allowed_routes.contains(&entry.route) {
                audit.capture(runtime, idx, entry, preferred, Eligibility::CredentialRoute);
                record_skip(runtime, alias_name, idx, "credential_route");
                return None;
            }
            if !cloud_route_permitted(
                runtime.policy.routes[idx].config.kind,
                cloud_allowed,
                allowed_routes,
            ) {
                audit.capture(runtime, idx, entry, preferred, Eligibility::CloudNotAllowed);
                record_skip(runtime, alias_name, idx, "cloud_not_allowed");
                return None;
            }
            if excluded.contains(&idx) {
                audit.capture(runtime, idx, entry, preferred, Eligibility::AlreadyTried);
                record_skip(runtime, alias_name, idx, "already_tried");
                return None;
            }
            if auto {
                auto_scope.push((idx, entry.priority, entry.fallback_only));
            }
            if let Some(reason) = state(idx) {
                if auto && reason == "full" {
                    // A lane may be freed between inspection and admission.
                    // Keep healthy but busy auto candidates for try_acquire.
                    audit.capture(runtime, idx, entry, preferred, Eligibility::Full);
                    return Some((idx, entry.priority, entry.fallback_only));
                }
                audit.capture(
                    runtime,
                    idx,
                    entry,
                    preferred,
                    Eligibility::from_reason(reason),
                );
                record_skip(runtime, alias_name, idx, reason);
                if reason == "capability" || reason == "streaming" {
                    for capability in
                        missing_capabilities(&runtime.policy.routes[idx].config, stream, needs)
                    {
                        info!(
                            alias = crate::audit::label(alias_name),
                            route = crate::audit::label(&runtime.policy.routes[idx].config.name),
                            reason,
                            missing_capability = capability.name(),
                            "route missing capability"
                        );
                    }
                }
                return None;
            }
            audit.capture(runtime, idx, entry, preferred, Eligibility::Eligible);
            Some((idx, entry.priority, entry.fallback_only))
        })
        .collect();

    // An existing lease may remain on a fallback route after primary recovery.
    // New assignments still obey the fallback gate.
    let pinned_eligible = preferred.is_some_and(|idx| candidates.iter().any(|c| c.0 == idx));
    if !pinned_eligible && candidates.iter().any(|c| !c.2) {
        for candidate in candidates.iter().filter(|c| c.2) {
            audit.update(runtime, candidate.0, Eligibility::FallbackGate);
            record_skip(runtime, alias_name, candidate.0, "fallback_gate")
        }
        candidates.retain(|c| !c.2);
    }
    // A permit may still be consumed by a probe or released by a completed request.
    // Re-rank after a failed acquisition to use the current admission state.
    let mut rescanned = false;
    loop {
        if candidates.is_empty() {
            // A bounded recheck closes the common race where a probe or
            // completed request frees a slot during the first sweep.
            // No spin or extra queue.
            if !auto || rescanned || !auto_scope.iter().any(|entry| state(entry.0).is_none()) {
                break;
            }
            rescanned = true;
            candidates = auto_scope
                .iter()
                .copied()
                .filter(|entry| matches!(state(entry.0), None | Some("full")))
                .collect();
            if candidates.is_empty() {
                break;
            }
        }
        if auto {
            // Snapshot each candidate once per rank pass. Permit releases
            // can race with selection, but the comparator must remain
            // internally consistent; try_acquire is the real authority.
            candidates.sort_by_cached_key(|(idx, priority, _)| {
                let free = runtime.semaphores[*idx].available_permits();
                let used = runtime.policy.routes[*idx].config.safe_concurrency - free;
                (
                    preferred != Some(*idx),
                    !advisory_routes.contains(idx),
                    used,
                    std::cmp::Reverse(free),
                    *priority,
                    selection.last_selected[*idx],
                )
            });
        } else {
            candidates.sort_by(|a, b| {
                let free_a = runtime.semaphores[a.0].available_permits();
                let free_b = runtime.semaphores[b.0].available_permits();
                let used_a = runtime.policy.routes[a.0].config.safe_concurrency - free_a;
                let used_b = runtime.policy.routes[b.0].config.safe_concurrency - free_b;
                used_a
                    .cmp(&used_b)
                    .then_with(|| free_b.cmp(&free_a))
                    .then_with(|| (preferred != Some(a.0)).cmp(&(preferred != Some(b.0))))
                    .then_with(|| a.1.cmp(&b.1))
                    .then_with(|| selection.last_selected[a.0].cmp(&selection.last_selected[b.0]))
            });
        }
        let candidate = candidates.remove(0);
        let (idx, priority, fallback_only) = candidate;
        check_deadlines()?;
        if auto
            && let Some(reason) = state(idx)
            && reason != "full"
        {
            record_skip(runtime, alias_name, idx, reason);
            audit.update(runtime, idx, Eligibility::from_reason(reason));
            continue;
        }
        let reason = candidates
            .first()
            .map_or(SelectionReason::OnlyEligible, |other| {
                if auto && preferred == Some(idx) && preferred != Some(other.0) {
                    return SelectionReason::AffinityPreferred;
                }
                if auto && advisory_routes.contains(&idx) && !advisory_routes.contains(&other.0) {
                    return SelectionReason::VelaPreferred;
                }
                let free = runtime.semaphores[idx].available_permits();
                let other_free = runtime.semaphores[other.0].available_permits();
                if free != other_free
                    || runtime.policy.routes[idx].config.safe_concurrency - free
                        != runtime.policy.routes[other.0].config.safe_concurrency - other_free
                {
                    SelectionReason::OccupancyRank
                } else if (preferred == Some(idx)) != (preferred == Some(other.0)) {
                    SelectionReason::AffinityTie
                } else if priority != other.1 {
                    SelectionReason::PriorityTie
                } else {
                    SelectionReason::RotationTie
                }
            });
        if let Ok(permit) = runtime.semaphores[idx].clone().try_acquire_owned() {
            check_deadlines()?;
            if auto
                && let Some(reason) = state(idx)
                && reason != "full"
            {
                record_skip(runtime, alias_name, idx, reason);
                audit.update(runtime, idx, Eligibility::from_reason(reason));
                // The permit is dropped without committing placement.
                continue;
            }
            if auto {
                audit.update(runtime, idx, Eligibility::Eligible);
                // Check immediately before the placement commit. If the
                // request expired, the permit drops without refreshing a
                // live lease, establishing a new lease or advancing rotation.
                check_deadlines()?;
            }
            selection.sequence += 1;
            selection.last_selected[idx] = selection.sequence;
            if let Some(key) = affinity_key {
                if !selection.leases.contains_key(key)
                    && selection.leases.len() >= MAX_AFFINITY_LEASES
                    && let Some(oldest) = selection
                        .leases
                        .iter()
                        .min_by_key(|(_, lease)| lease.last_seen)
                        .map(|(key, _)| *key)
                {
                    selection.leases.remove(&oldest);
                }
                let created_at = selection
                    .leases
                    .get(key)
                    .map_or(now, |lease| lease.created_at);
                selection.leases.insert(
                    *key,
                    AffinityLease {
                        route_idx: idx,
                        created_at,
                        last_seen: now,
                    },
                );
                if preferred == Some(idx) {
                    runtime.affinity_hits.fetch_add(1, Ordering::Relaxed);
                } else if preferred.is_some() {
                    runtime.affinity_rebinds.fetch_add(1, Ordering::Relaxed);
                }
            }
            record_attempt(runtime, idx);
            audit.emit(runtime, alias_name, excluded.len() + 1, Some(idx), reason);
            info!(
                alias = crate::audit::label(alias_name),
                route = crate::audit::label(&runtime.policy.routes[idx].config.name),
                priority = priority,
                affinity_hit = preferred == Some(idx),
                "route selected"
            );
            let fallback_reason = fallback_only.then_some(if pinned_eligible {
                "existing_affinity"
            } else {
                "no_eligible_primary"
            });
            return Ok(SelectedRoute {
                idx,
                permit,
                reason: reason.name(),
                fallback_reason,
            });
        }
        record_skip(runtime, alias_name, idx, "race_full");
        audit.update(runtime, idx, Eligibility::RaceFull);
        if preferred == Some(idx) && candidates.iter().any(|c| !c.2) {
            for candidate in candidates.iter().filter(|c| c.2) {
                audit.update(runtime, candidate.0, Eligibility::FallbackGate);
                record_skip(runtime, alias_name, candidate.0, "fallback_gate");
            }
            candidates.retain(|c| !c.2);
        }
    }
    check_deadlines()?;
    // Classify the final authorized/compatible snapshot. If capacity has
    // changed again, do not report saturation based on the earlier attempts.
    let mut observed_free = false;
    let mut observed_full = false;
    for entry in &auto_scope {
        match state(entry.0) {
            None => observed_free = true,
            Some("full") => observed_full = true,
            _ => (),
        }
    }
    if auto {
        check_deadlines()?;
    }
    let (failure, reason) = if observed_free {
        (SelectionFailure::Changed, SelectionReason::CapacityChanged)
    } else if observed_full {
        (
            SelectionFailure::Capacity,
            SelectionReason::CapacityExhausted,
        )
    } else {
        (SelectionFailure::Unavailable, SelectionReason::NoEligible)
    };
    audit.emit(runtime, alias_name, excluded.len() + 1, None, reason);
    Err(failure)
}

#[cfg(test)]
mod cloud_permission_tests {
    use super::*;

    #[test]
    fn a_cloud_route_needs_the_opt_in_and_an_explicit_route_list() {
        let named = vec!["openai-chat".to_string()];
        let cloud = config::RouteKind::Cloud;
        assert!(cloud_route_permitted(cloud, true, &named));
        assert!(
            !cloud_route_permitted(cloud, false, &named),
            "no cloud_allowed"
        );
        assert!(
            !cloud_route_permitted(cloud, true, &[]),
            "empty allowed_routes means every route"
        );
        assert!(!cloud_route_permitted(cloud, false, &[]));
    }

    #[test]
    fn other_routes_ignore_the_cloud_grant() {
        for kind in [
            config::RouteKind::Local,
            config::RouteKind::Headroom,
            config::RouteKind::Embedding,
        ] {
            assert!(cloud_route_permitted(kind, false, &[]));
            assert!(cloud_route_permitted(kind, true, &["x".to_string()]));
        }
    }
}
