<?php
/**
 * Plugin bootstrap: hooks, cron scheduling, lifecycle.
 *
 * @package SpiderFarmerStockSync
 */

defined( 'ABSPATH' ) || exit;

/**
 * Main controller (singleton).
 */
class SFSS_Plugin {

	/**
	 * Singleton instance.
	 *
	 * @var SFSS_Plugin|null
	 */
	private static $instance = null;

	/**
	 * Boot / return the singleton.
	 *
	 * @return SFSS_Plugin
	 */
	public static function instance() {
		if ( null === self::$instance ) {
			self::$instance = new self();
		}
		return self::$instance;
	}

	/**
	 * Wire up hooks.
	 */
	private function __construct() {
		// The daily cron job.
		add_action( SFSS_CRON_HOOK, array( $this, 'run_scheduled_sync' ) );

		// Make sure the event exists (self-heals if WP-Cron was cleared).
		add_action( 'init', array( $this, 'maybe_schedule' ) );

		// Admin UI.
		if ( is_admin() ) {
			new SFSS_Admin();
		}

		// WP-CLI command: `wp sfss sync [--dry-run]`.
		if ( defined( 'WP_CLI' ) && WP_CLI ) {
			WP_CLI::add_command( 'sfss', 'SFSS_CLI_Command' );
		}
	}

	/**
	 * Cron callback.
	 *
	 * @return void
	 */
	public function run_scheduled_sync() {
		if ( 'yes' !== SFSS_Settings::get( 'enabled' ) ) {
			return;
		}
		SFSS_Sync::run( false );
	}

	/**
	 * Ensure the daily event is scheduled at the configured hour.
	 *
	 * @return void
	 */
	public function maybe_schedule() {
		if ( ! wp_next_scheduled( SFSS_CRON_HOOK ) ) {
			wp_schedule_event( self::next_run_timestamp(), 'daily', SFSS_CRON_HOOK );
		}
	}

	/**
	 * Compute the next timestamp for the configured cron hour (site timezone).
	 *
	 * @return int Unix timestamp.
	 */
	public static function next_run_timestamp() {
		$hour = (int) SFSS_Settings::get( 'cron_hour', 4 );
		$hour = max( 0, min( 23, $hour ) );

		$now      = current_time( 'timestamp' ); // phpcs:ignore WordPress.DateTime.CurrentTimeTimestamp.Requested
		$today    = strtotime( gmdate( 'Y-m-d', $now ) . ' ' . sprintf( '%02d:00:00', $hour ) );
		$next_utc = $today - ( $now - time() ); // Convert the site-time target back to a UTC timestamp.

		if ( $next_utc <= time() ) {
			$next_utc += DAY_IN_SECONDS;
		}
		return $next_utc;
	}

	/**
	 * Reschedule the cron event (used when the hour setting changes).
	 *
	 * @return void
	 */
	public static function reschedule() {
		wp_clear_scheduled_hook( SFSS_CRON_HOOK );
		wp_schedule_event( self::next_run_timestamp(), 'daily', SFSS_CRON_HOOK );
	}

	/**
	 * Activation hook.
	 *
	 * @return void
	 */
	public static function activate() {
		if ( false === get_option( SFSS_Settings::OPTION_KEY, false ) ) {
			SFSS_Settings::update( SFSS_Settings::defaults() );
		}
		if ( ! wp_next_scheduled( SFSS_CRON_HOOK ) ) {
			wp_schedule_event( self::next_run_timestamp(), 'daily', SFSS_CRON_HOOK );
		}
	}

	/**
	 * Deactivation hook.
	 *
	 * @return void
	 */
	public static function deactivate() {
		wp_clear_scheduled_hook( SFSS_CRON_HOOK );
	}
}

/**
 * WP-CLI command wrapper.
 */
if ( defined( 'WP_CLI' ) && WP_CLI ) {

	/**
	 * Spider Farmer stock sync commands.
	 */
	class SFSS_CLI_Command {

		/**
		 * Run the stock synchronisation.
		 *
		 * ## OPTIONS
		 *
		 * [--dry-run]
		 * : Preview the changes without saving anything.
		 *
		 * ## EXAMPLES
		 *
		 *     wp sfss sync
		 *     wp sfss sync --dry-run
		 *
		 * @param array $args       Positional args.
		 * @param array $assoc_args Named args.
		 * @return void
		 */
		public function sync( $args, $assoc_args ) {
			$dry_run = isset( $assoc_args['dry-run'] );
			$result  = SFSS_Sync::run( $dry_run );

			if ( empty( $result['success'] ) ) {
				WP_CLI::error( $result['message'] );
			}

			WP_CLI::success(
				sprintf(
					'%sRows: %d | Updated: %d | Unchanged: %d | Suspended: %d | Not found: %d',
					$dry_run ? '[DRY RUN] ' : '',
					$result['total'],
					$result['updated'],
					$result['unchanged'],
					$result['suspended'],
					$result['not_found']
				)
			);
		}
	}
}
