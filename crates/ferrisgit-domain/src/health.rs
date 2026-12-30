use async_trait::async_trait;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComponentHealth {
    Up,
    Down(String),
}

impl ComponentHealth {
    pub fn status_str(&self) -> &'static str {
        match self {
            ComponentHealth::Up => "up",
            ComponentHealth::Down(_) => "down",
        }
    }

    pub fn detail(&self) -> Option<String> {
        match self {
            ComponentHealth::Up => None,
            ComponentHealth::Down(message) => Some(message.clone()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct DatabaseHealth {
    pub status: ComponentHealth,
    pub response_time_ms: u64,
    pub active_connections: u32,
    pub max_connections: u32,
    pub server_version: Option<String>,
}

#[async_trait]
pub trait HealthCheckPort: Send + Sync {
    async fn check(&self) -> DatabaseHealth;
}

#[derive(Debug, Clone)]
pub struct StorageHealth {
    pub status: ComponentHealth,
    pub used_bytes: u64,
    pub free_bytes: u64,
    pub total_bytes: u64,
}

impl StorageHealth {
    /// Whether what is left should be kept for the server itself, whose database may be on the same disk: a twentieth of
    /// it, 5 GiB at most. A disk that couldn't be read isn't full.
    pub fn is_nearly_full(&self) -> bool {
        const MOST_KEPT_BYTES: u64 = 5 * 1024 * 1024 * 1024;
        self.status == ComponentHealth::Up
            && self.free_bytes < (self.total_bytes / 20).min(MOST_KEPT_BYTES)
    }
}

#[async_trait]
pub trait StorageHealthCheckPort: Send + Sync {
    async fn check(&self) -> StorageHealth;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn up_has_no_detail_and_reports_status_up() {
        assert_eq!(ComponentHealth::Up.status_str(), "up");
        assert_eq!(ComponentHealth::Up.detail(), None);
    }

    #[test]
    fn a_disk_is_nearly_full_before_it_is() {
        const GIB: u64 = 1024 * 1024 * 1024;
        let disk = |total: u64, free: u64| StorageHealth {
            status: ComponentHealth::Up,
            used_bytes: total - free,
            free_bytes: free,
            total_bytes: total,
        };
        assert!(!disk(20 * GIB, 2 * GIB).is_nearly_full());
        assert!(disk(20 * GIB, GIB / 2).is_nearly_full());
        assert!(!disk(2000 * GIB, 6 * GIB).is_nearly_full());
        assert!(disk(2000 * GIB, 4 * GIB).is_nearly_full());
        let unknown = StorageHealth {
            status: ComponentHealth::Down("no answer".to_string()),
            ..disk(0, 0)
        };
        assert!(!unknown.is_nearly_full());
    }

    #[test]
    fn down_carries_its_message_as_detail_and_reports_status_down() {
        let health = ComponentHealth::Down("connection refused".to_string());
        assert_eq!(health.status_str(), "down");
        assert_eq!(health.detail(), Some("connection refused".to_string()));
    }
}
