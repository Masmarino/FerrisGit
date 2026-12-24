-- The audit log is read newest first, among the far more numerous events of pipelines and jobs.
CREATE INDEX domain_events_security_idx ON domain_events (id DESC) WHERE aggregate_type = 'Security';
