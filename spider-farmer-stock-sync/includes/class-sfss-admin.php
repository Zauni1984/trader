<?php
/**
 * Admin settings page and manual actions.
 *
 * @package SpiderFarmerStockSync
 */

defined( 'ABSPATH' ) || exit;

/**
 * Renders the settings screen under WooCommerce and handles form/actions.
 */
class SFSS_Admin {

	const PAGE_SLUG  = 'sfss-stock-sync';
	const NONCE_SAVE = 'sfss_save_settings';
	const NONCE_RUN  = 'sfss_run_sync';

	/**
	 * Transient key for a one-off preview report shown after a manual run.
	 *
	 * @var string
	 */
	private $preview = null;

	/**
	 * Hook into the admin menu and actions.
	 */
	public function __construct() {
		add_action( 'admin_menu', array( $this, 'register_menu' ) );
		add_action( 'admin_post_sfss_save', array( $this, 'handle_save' ) );
		add_action( 'admin_post_sfss_run', array( $this, 'handle_run' ) );
		add_action( 'admin_notices', array( $this, 'woocommerce_notice' ) );
	}

	/**
	 * Warn if WooCommerce is missing.
	 *
	 * @return void
	 */
	public function woocommerce_notice() {
		if ( class_exists( 'WooCommerce' ) ) {
			return;
		}
		if ( ! current_user_can( 'activate_plugins' ) ) {
			return;
		}
		echo '<div class="notice notice-error"><p>';
		echo esc_html__( 'Spider Farmer Stock Sync benötigt ein aktives WooCommerce.', 'spider-farmer-stock-sync' );
		echo '</p></div>';
	}

	/**
	 * Add the submenu page.
	 *
	 * @return void
	 */
	public function register_menu() {
		$parent = class_exists( 'WooCommerce' ) ? 'woocommerce' : 'options-general.php';

		add_submenu_page(
			$parent,
			__( 'Spider Farmer Stock Sync', 'spider-farmer-stock-sync' ),
			__( 'Spider Farmer Stock', 'spider-farmer-stock-sync' ),
			'manage_woocommerce',
			self::PAGE_SLUG,
			array( $this, 'render_page' )
		);
	}

	/**
	 * Capability guard shared by the action handlers.
	 *
	 * @return void
	 */
	private function guard() {
		if ( ! current_user_can( 'manage_woocommerce' ) ) {
			wp_die( esc_html__( 'Keine Berechtigung.', 'spider-farmer-stock-sync' ) );
		}
	}

	/**
	 * Persist submitted settings.
	 *
	 * @return void
	 */
	public function handle_save() {
		$this->guard();
		check_admin_referer( self::NONCE_SAVE );

		$in       = wp_unslash( $_POST );
		$old_hour = (int) SFSS_Settings::get( 'cron_hour', 4 );

		$settings = array(
			'enabled'             => ( isset( $in['enabled'] ) && '1' === $in['enabled'] ) ? 'yes' : 'no',
			'source_url'          => isset( $in['source_url'] ) ? esc_url_raw( trim( (string) $in['source_url'] ) ) : '',
			'sku_column'          => isset( $in['sku_column'] ) ? sanitize_text_field( $in['sku_column'] ) : 'A',
			'stock_column'        => isset( $in['stock_column'] ) ? sanitize_text_field( $in['stock_column'] ) : 'E',
			'low_stock_threshold' => isset( $in['low_stock_threshold'] ) ? max( 0, (int) $in['low_stock_threshold'] ) : 10,
			'low_stock_action'    => ( isset( $in['low_stock_action'] ) && 'real' === $in['low_stock_action'] ) ? 'real' : 'outofstock',
			'max_quantity'        => isset( $in['max_quantity'] ) ? max( 0, (int) $in['max_quantity'] ) : 0,
			'manage_stock'        => ( isset( $in['manage_stock'] ) && '1' === $in['manage_stock'] ) ? 'yes' : 'no',
			'cron_hour'           => isset( $in['cron_hour'] ) ? max( 0, min( 23, (int) $in['cron_hour'] ) ) : 4,
			'missing_action'      => ( isset( $in['missing_action'] ) && 'outofstock' === $in['missing_action'] ) ? 'outofstock' : 'ignore',
			'log_limit'           => isset( $in['log_limit'] ) ? max( 10, min( 500, (int) $in['log_limit'] ) ) : 50,
		);

		SFSS_Settings::update( $settings );

		if ( $old_hour !== $settings['cron_hour'] ) {
			SFSS_Plugin::reschedule();
		}

		wp_safe_redirect( add_query_arg( array( 'page' => self::PAGE_SLUG, 'sfss_saved' => '1' ), admin_url( 'admin.php' ) ) );
		exit;
	}

	/**
	 * Handle a manual sync or dry-run.
	 *
	 * @return void
	 */
	public function handle_run() {
		$this->guard();
		check_admin_referer( self::NONCE_RUN );

		$dry_run = ! ( isset( $_POST['live'] ) && '1' === $_POST['live'] );
		$result  = SFSS_Sync::run( $dry_run );

		set_transient( 'sfss_preview_' . get_current_user_id(), $result, 5 * MINUTE_IN_SECONDS );

		wp_safe_redirect(
			add_query_arg(
				array(
					'page'         => self::PAGE_SLUG,
					'sfss_ran'     => $dry_run ? 'dry' : 'live',
				),
				admin_url( 'admin.php' )
			)
		);
		exit;
	}

	/**
	 * Render the settings + status page.
	 *
	 * @return void
	 */
	public function render_page() {
		$this->guard();
		$s        = SFSS_Settings::all();
		$last     = SFSS_Logger::last_result();
		$preview  = get_transient( 'sfss_preview_' . get_current_user_id() );
		$next_run = wp_next_scheduled( SFSS_CRON_HOOK );
		?>
		<div class="wrap">
			<h1><?php esc_html_e( 'Spider Farmer Stock Sync', 'spider-farmer-stock-sync' ); ?></h1>

			<?php if ( isset( $_GET['sfss_saved'] ) ) : // phpcs:ignore WordPress.Security.NonceVerification.Recommended ?>
				<div class="notice notice-success is-dismissible"><p><?php esc_html_e( 'Einstellungen gespeichert.', 'spider-farmer-stock-sync' ); ?></p></div>
			<?php endif; ?>

			<?php if ( isset( $_GET['sfss_ran'] ) ) : // phpcs:ignore WordPress.Security.NonceVerification.Recommended ?>
				<div class="notice notice-info is-dismissible"><p>
					<?php echo 'dry' === $_GET['sfss_ran'] // phpcs:ignore WordPress.Security.NonceVerification.Recommended
						? esc_html__( 'Testlauf (Vorschau) abgeschlossen – es wurde nichts gespeichert.', 'spider-farmer-stock-sync' )
						: esc_html__( 'Synchronisierung ausgeführt.', 'spider-farmer-stock-sync' ); ?>
				</p></div>
			<?php endif; ?>

			<h2 class="title"><?php esc_html_e( 'Status', 'spider-farmer-stock-sync' ); ?></h2>
			<table class="widefat striped" style="max-width:820px">
				<tbody>
					<tr>
						<th style="width:230px"><?php esc_html_e( 'Automatische Synchronisierung', 'spider-farmer-stock-sync' ); ?></th>
						<td>
							<?php if ( 'yes' === $s['enabled'] ) : ?>
								<span style="color:#2271b1;font-weight:600"><?php esc_html_e( 'Aktiv', 'spider-farmer-stock-sync' ); ?></span>
							<?php else : ?>
								<span style="color:#b32d2e;font-weight:600"><?php esc_html_e( 'Deaktiviert', 'spider-farmer-stock-sync' ); ?></span>
							<?php endif; ?>
						</td>
					</tr>
					<tr>
						<th><?php esc_html_e( 'Nächster geplanter Lauf', 'spider-farmer-stock-sync' ); ?></th>
						<td>
							<?php
							echo $next_run
								? esc_html( get_date_from_gmt( gmdate( 'Y-m-d H:i:s', $next_run ), 'd.m.Y H:i' ) )
								: esc_html__( 'nicht geplant', 'spider-farmer-stock-sync' );
							?>
						</td>
					</tr>
					<tr>
						<th><?php esc_html_e( 'Letzter Lauf', 'spider-farmer-stock-sync' ); ?></th>
						<td><?php echo $last ? $this->format_result_line( $last ) : esc_html__( 'noch nie', 'spider-farmer-stock-sync' ); ?></td>
					</tr>
				</tbody>
			</table>

			<h2 class="title"><?php esc_html_e( 'Jetzt ausführen', 'spider-farmer-stock-sync' ); ?></h2>
			<form method="post" action="<?php echo esc_url( admin_url( 'admin-post.php' ) ); ?>">
				<?php wp_nonce_field( self::NONCE_RUN ); ?>
				<input type="hidden" name="action" value="sfss_run" />
				<p>
					<button type="submit" name="live" value="0" class="button button-secondary"><?php esc_html_e( 'Testlauf (Vorschau, ohne Speichern)', 'spider-farmer-stock-sync' ); ?></button>
					<button type="submit" name="live" value="1" class="button button-primary" onclick="return confirm('<?php echo esc_js( __( 'Bestände jetzt live aktualisieren?', 'spider-farmer-stock-sync' ) ); ?>');"><?php esc_html_e( 'Jetzt synchronisieren', 'spider-farmer-stock-sync' ); ?></button>
				</p>
			</form>

			<?php $this->render_preview( $preview ); ?>

			<h2 class="title"><?php esc_html_e( 'Einstellungen', 'spider-farmer-stock-sync' ); ?></h2>
			<form method="post" action="<?php echo esc_url( admin_url( 'admin-post.php' ) ); ?>">
				<?php wp_nonce_field( self::NONCE_SAVE ); ?>
				<input type="hidden" name="action" value="sfss_save" />
				<table class="form-table" role="presentation">
					<tr>
						<th scope="row"><?php esc_html_e( 'Automatik aktivieren', 'spider-farmer-stock-sync' ); ?></th>
						<td>
							<label><input type="checkbox" name="enabled" value="1" <?php checked( 'yes', $s['enabled'] ); ?> /> <?php esc_html_e( 'Täglichen Abgleich aktivieren', 'spider-farmer-stock-sync' ); ?></label>
						</td>
					</tr>
					<tr>
						<th scope="row"><label for="sfss_source_url"><?php esc_html_e( 'CSV-Quelle (Google Sheet)', 'spider-farmer-stock-sync' ); ?></label></th>
						<td>
							<input type="url" id="sfss_source_url" name="source_url" class="large-text code" value="<?php echo esc_attr( $s['source_url'] ); ?>" placeholder="https://docs.google.com/spreadsheets/d/.../pub?gid=0&single=true&output=csv" />
							<p class="description">
								<?php esc_html_e( 'Entweder ein „Im Web veröffentlichen“-CSV-Link oder eine normale Sheet-URL (wird automatisch in einen CSV-Export umgewandelt). Der ausgewählte Tab (gid) bleibt erhalten.', 'spider-farmer-stock-sync' ); ?>
							</p>
						</td>
					</tr>
					<tr>
						<th scope="row"><?php esc_html_e( 'Spaltenzuordnung', 'spider-farmer-stock-sync' ); ?></th>
						<td>
							<label><?php esc_html_e( 'SKU-Spalte', 'spider-farmer-stock-sync' ); ?>
								<input type="text" name="sku_column" value="<?php echo esc_attr( $s['sku_column'] ); ?>" size="4" />
							</label>
							&nbsp;&nbsp;
							<label><?php esc_html_e( 'Bestands-Spalte (EU)', 'spider-farmer-stock-sync' ); ?>
								<input type="text" name="stock_column" value="<?php echo esc_attr( $s['stock_column'] ); ?>" size="4" />
							</label>
							<p class="description"><?php esc_html_e( 'Standard: SKU = A, EU-Bestand = E (beginnt bei E5). Spaltenbuchstaben oder 0-basierte Indizes sind möglich.', 'spider-farmer-stock-sync' ); ?></p>
						</td>
					</tr>
					<tr>
						<th scope="row"><label for="sfss_threshold"><?php esc_html_e( 'Mindestbestand', 'spider-farmer-stock-sync' ); ?></label></th>
						<td>
							<input type="number" id="sfss_threshold" name="low_stock_threshold" value="<?php echo esc_attr( $s['low_stock_threshold'] ); ?>" min="0" size="5" />
							<p class="description"><?php esc_html_e( 'Produkte mit weniger Einheiten gelten als „vom Verkauf ausgesetzt“ (Spider-Farmer-Regel: < 10).', 'spider-farmer-stock-sync' ); ?></p>
						</td>
					</tr>
					<tr>
						<th scope="row"><?php esc_html_e( 'Verhalten unter Mindestbestand', 'spider-farmer-stock-sync' ); ?></th>
						<td>
							<label><input type="radio" name="low_stock_action" value="outofstock" <?php checked( 'outofstock', $s['low_stock_action'] ); ?> /> <?php esc_html_e( 'Menge 0 setzen & „nicht vorrätig“ (empfohlen)', 'spider-farmer-stock-sync' ); ?></label><br />
							<label><input type="radio" name="low_stock_action" value="real" <?php checked( 'real', $s['low_stock_action'] ); ?> /> <?php esc_html_e( 'Echte (niedrige) Menge übernehmen', 'spider-farmer-stock-sync' ); ?></label>
						</td>
					</tr>
					<tr>
						<th scope="row"><label for="sfss_max_qty"><?php esc_html_e( 'Maximale Menge (Deckel)', 'spider-farmer-stock-sync' ); ?></label></th>
						<td>
							<input type="number" id="sfss_max_qty" name="max_quantity" value="<?php echo esc_attr( $s['max_quantity'] ); ?>" min="0" size="6" />
							<p class="description"><?php esc_html_e( '0 = kein Deckel. Begrenzt die im Shop angezeigte Menge, damit nicht der komplette EU-Pool ausgewiesen wird.', 'spider-farmer-stock-sync' ); ?></p>
						</td>
					</tr>
					<tr>
						<th scope="row"><?php esc_html_e( 'Lagerverwaltung', 'spider-farmer-stock-sync' ); ?></th>
						<td>
							<label><input type="checkbox" name="manage_stock" value="1" <?php checked( 'yes', $s['manage_stock'] ); ?> /> <?php esc_html_e( 'WooCommerce-Lagerverwaltung für abgeglichene Produkte aktivieren und Menge setzen', 'spider-farmer-stock-sync' ); ?></label>
						</td>
					</tr>
					<tr>
						<th scope="row"><?php esc_html_e( 'Produkte ohne Sheet-Eintrag', 'spider-farmer-stock-sync' ); ?></th>
						<td>
							<label><input type="radio" name="missing_action" value="ignore" <?php checked( 'ignore', $s['missing_action'] ); ?> /> <?php esc_html_e( 'Unverändert lassen (empfohlen)', 'spider-farmer-stock-sync' ); ?></label><br />
							<label><input type="radio" name="missing_action" value="outofstock" <?php checked( 'outofstock', $s['missing_action'] ); ?> /> <?php esc_html_e( 'Spider-Farmer-Produkte (SKU SF/SE/SUPP/…) ohne Eintrag auf „nicht vorrätig“ setzen', 'spider-farmer-stock-sync' ); ?></label>
						</td>
					</tr>
					<tr>
						<th scope="row"><label for="sfss_cron_hour"><?php esc_html_e( 'Uhrzeit des täglichen Laufs', 'spider-farmer-stock-sync' ); ?></label></th>
						<td>
							<input type="number" id="sfss_cron_hour" name="cron_hour" value="<?php echo esc_attr( $s['cron_hour'] ); ?>" min="0" max="23" size="4" /> <?php esc_html_e( 'Uhr (Server-/Shop-Zeitzone)', 'spider-farmer-stock-sync' ); ?>
						</td>
					</tr>
					<tr>
						<th scope="row"><label for="sfss_log_limit"><?php esc_html_e( 'Log-Einträge', 'spider-farmer-stock-sync' ); ?></label></th>
						<td>
							<input type="number" id="sfss_log_limit" name="log_limit" value="<?php echo esc_attr( $s['log_limit'] ); ?>" min="10" max="500" size="5" />
						</td>
					</tr>
				</table>
				<?php submit_button( __( 'Einstellungen speichern', 'spider-farmer-stock-sync' ) ); ?>
			</form>

			<?php $this->render_log(); ?>
		</div>
		<?php
	}

	/**
	 * Render the preview / result detail table.
	 *
	 * @param mixed $result Stored result or false.
	 * @return void
	 */
	private function render_preview( $result ) {
		if ( ! is_array( $result ) ) {
			return;
		}

		echo '<h3>' . esc_html__( 'Ergebnis des letzten manuellen Laufs', 'spider-farmer-stock-sync' ) . '</h3>';
		echo '<p>' . $this->format_result_line( $result ) . '</p>'; // phpcs:ignore WordPress.Security.EscapeOutput.OutputNotEscaped

		if ( ! empty( $result['changes'] ) ) {
			echo '<table class="widefat striped" style="max-width:960px">';
			echo '<thead><tr>';
			echo '<th>SKU</th><th>' . esc_html__( 'Produkt', 'spider-farmer-stock-sync' ) . '</th>';
			echo '<th>' . esc_html__( 'EU-Bestand', 'spider-farmer-stock-sync' ) . '</th>';
			echo '<th>' . esc_html__( 'Menge alt → neu', 'spider-farmer-stock-sync' ) . '</th>';
			echo '<th>' . esc_html__( 'Status alt → neu', 'spider-farmer-stock-sync' ) . '</th>';
			echo '</tr></thead><tbody>';
			foreach ( $result['changes'] as $c ) {
				$flag = ! empty( $c['suspended'] ) ? ' style="background:#fcf0f1"' : '';
				echo '<tr' . $flag . '>'; // phpcs:ignore WordPress.Security.EscapeOutput.OutputNotEscaped
				echo '<td><code>' . esc_html( $c['sku'] ) . '</code></td>';
				echo '<td>' . esc_html( $c['name'] ) . '</td>';
				echo '<td>' . ( null === $c['supplier_qty'] ? '&ndash;' : esc_html( $c['supplier_qty'] ) ) . '</td>';
				echo '<td>' . esc_html( ( null === $c['old_qty'] ? '–' : $c['old_qty'] ) . ' → ' . $c['new_qty'] ) . '</td>';
				echo '<td>' . esc_html( $c['old_status'] . ' → ' . $c['new_status'] ) . '</td>';
				echo '</tr>';
			}
			echo '</tbody></table>';
		}

		if ( ! empty( $result['not_found_skus'] ) ) {
			echo '<details style="margin-top:12px"><summary>' . sprintf(
				/* translators: %d: number of unmatched SKUs. */
				esc_html__( '%d SKUs ohne passendes Produkt (Details)', 'spider-farmer-stock-sync' ),
				(int) $result['not_found']
			) . '</summary><p><code>' . esc_html( implode( ', ', $result['not_found_skus'] ) ) . '</code></p></details>';
		}
	}

	/**
	 * Format a one-line summary of a result array.
	 *
	 * @param array $r Result summary.
	 * @return string HTML.
	 */
	private function format_result_line( $r ) {
		$time = isset( $r['time'] ) ? esc_html( $r['time'] ) : '';
		$dry  = ! empty( $r['dry_run'] ) ? ' <em>(' . esc_html__( 'Testlauf', 'spider-farmer-stock-sync' ) . ')</em>' : '';

		if ( empty( $r['success'] ) ) {
			return '<span style="color:#b32d2e">' . esc_html( $r['message'] ) . '</span> <small>' . $time . '</small>';
		}

		return sprintf(
			'%s%s<br><small>%s · %s</small>',
			esc_html( $r['message'] ),
			$dry, // Already escaped above.
			$time,
			esc_html(
				sprintf(
					/* translators: 1: suspended, 2: restocked, 3: duration. */
					__( 'ausgesetzt: %1$d · wieder vorrätig: %2$d · Dauer: %3$ss', 'spider-farmer-stock-sync' ),
					(int) $r['suspended'],
					(int) $r['restocked'],
					isset( $r['duration'] ) ? $r['duration'] : 0
				)
			)
		);
	}

	/**
	 * Render the rolling log table.
	 *
	 * @return void
	 */
	private function render_log() {
		$log = SFSS_Logger::get_log();
		if ( empty( $log ) ) {
			return;
		}
		echo '<h2 class="title">' . esc_html__( 'Protokoll', 'spider-farmer-stock-sync' ) . '</h2>';
		echo '<table class="widefat striped" style="max-width:960px"><thead><tr><th style="width:160px">' . esc_html__( 'Zeit', 'spider-farmer-stock-sync' ) . '</th><th style="width:80px">' . esc_html__( 'Level', 'spider-farmer-stock-sync' ) . '</th><th>' . esc_html__( 'Meldung', 'spider-farmer-stock-sync' ) . '</th></tr></thead><tbody>';
		foreach ( array_reverse( $log ) as $entry ) {
			echo '<tr><td>' . esc_html( $entry['time'] ) . '</td><td>' . esc_html( $entry['level'] ) . '</td><td>' . esc_html( $entry['message'] ) . '</td></tr>';
		}
		echo '</tbody></table>';
	}
}
