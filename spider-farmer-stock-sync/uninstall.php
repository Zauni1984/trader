<?php
/**
 * Uninstall cleanup.
 *
 * @package SpiderFarmerStockSync
 */

defined( 'WP_UNINSTALL_PLUGIN' ) || exit;

wp_clear_scheduled_hook( 'sfss_daily_sync' );

delete_option( 'sfss_settings' );
delete_option( 'sfss_log' );
delete_option( 'sfss_last_result' );
